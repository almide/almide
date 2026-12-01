(* Almide trust spine — the keyed table's tree, as an invariant of the table.

   GuardPartTreeIns.v shows the insert routine leaves a tree of the slots it
   was given and the new one. Here that is said of the TABLE (its root word,
   its count), and joined to the theorems that say a put has an execution:

     ones c         the numbers 1 .. c.
     tree_tab c t m the table at `t` in memory `m`: its root word holds a
                    tree whose slots are 1 .. c, each once, every height
                    word the height; slot 0's three words are 0; the count
                    word is `c`.
     tree_new       the table the routine of GuardPartMNew.v makes is
                    `tree_tab 0`.
     tree_tab_ok    `tree_tab c` gives what the execution theorems ask of a
                    table: GuardPartInsFrame.v's `tab_ok c` (child words and
                    root no greater than the count), and A RANK THAT FALLS
                    AT EVERY CHILD -- the height word. The premise "the
                    child words come to no cycle" of GuardPartInsRuns.v and
                    GuardPartPutRuns.v is so no premise of a `tree_tab`.
     tree_put       whatever the insertion answers from the root, stored in
                    the root word: `tree_tab (c + 1)`, the room word as it
                    was.
     msets_string_room_keeps
                    of a put `msets_whole` answers `true` for (comparison:
                    the strings' order), called from an empty stack on a
                    `tree_tab c` with room: EVERY execution that follows its
                    calls and ends, ends in a `tree_tab (c + 1)` at the same
                    address with the same room word.
     msets_string_room_tree
                    and THERE IS such an execution -- with no premise on the
                    child words.

   NOT SAID: the table without room (the put that grows it: the new block is
   the allocator's, GuardPartPutFullRuns.v); that the tree is balanced or
   ordered by its keys; which entry a slot holds. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns GuardPartInsState
  GuardPartTree GuardPartTreeBal GuardPartTreeIns.
Import ListNotations.
Open Scope Z_scope.

(* ── the numbers 1 .. c ── *)

Definition ones (c : Z) : list Z := map Z.of_nat (seq 1 (Z.to_nat c)).

Lemma ones_in : forall c i, In i (ones c) <-> 1 <= i <= c.
Proof.
  intros c i. unfold ones. rewrite in_map_iff. split.
  - intros (k & <- & Hk). apply in_seq in Hk. lia.
  - intros H. exists (Z.to_nat i). split; [lia | apply in_seq; lia].
Qed.

Lemma ones_nodup : forall c, NoDup (ones c).
Proof.
  intros c. unfold ones. generalize (seq_NoDup (Z.to_nat c) 1). generalize (seq 1 (Z.to_nat c)).
  intros l H. induction H as [|a l Ha Hl IH]; cbn [map]; constructor; [| exact IH].
  rewrite in_map_iff. intros (k & E & Hk). apply Nat2Z.inj in E. subst k. exact (Ha Hk).
Qed.

Lemma ones_next : forall c, 0 <= c -> Permutation (c + 1 :: ones c) (ones (c + 1)).
Proof.
  intros c H. apply NoDup_Permutation.
  - constructor; [rewrite ones_in; lia | apply ones_nodup].
  - apply ones_nodup.
  - intros x. split.
    + intros [<- | Hx]; apply ones_in; [lia | apply ones_in in Hx; lia].
    + intros Hx. apply ones_in in Hx. destruct (Z.eq_dec x (c + 1)) as [-> | Nx]; [left; reflexivity |].
      right. apply ones_in. lia.
Qed.

(* ── the table ── *)

Definition tree_tab (c t : Z) (m : Z -> Z) : Prop :=
  exists T, holds t m T (word m (u32 t + 24)) /\ Permutation (nodes T) (ones c)
    /\ zero0 t m /\ fld m t 0 40 = 0 /\ fld m t 0 44 = 0 /\ word m (u32 t + 28) = c.

(* A slot of a tree is the root of a tree of the tree's slots. *)
Lemma sub_holds : forall t m T x, holds t m T x -> forall i, In i (nodes T) ->
  exists l r, holds t m (Nd i l r) i
              /\ (forall j, In j (nodes l) -> In j (nodes T)) /\ (forall j, In j (nodes r) -> In j (nodes T)).
Proof.
  intros t m T. induction T as [|a l IHl r IHr]; intros x H i Hi; [destruct Hi |].
  pose proof H as H0. cbn [holds] in H. destruct H as (-> & Hl & Hr & Hh).
  cbn [nodes] in Hi. destruct Hi as [<- | Hi].
  - exists l, r. split; [exact H0 |].
    split; intros j Hj; cbn [nodes]; right; apply in_or_app; [left | right]; exact Hj.
  - apply in_app_or in Hi. destruct Hi as [Hi | Hi].
    + destruct (IHl _ Hl i Hi) as (l' & r' & H1 & I1 & I2). exists l', r'. split; [exact H1 |].
      split; intros j Hj; cbn [nodes]; right; apply in_or_app; left; [exact (I1 j Hj) | exact (I2 j Hj)].
    + destruct (IHr _ Hr i Hi) as (l' & r' & H1 & I1 & I2). exists l', r'. split; [exact H1 |].
      split; intros j Hj; cbn [nodes]; right; apply in_or_app; right; [exact (I1 j Hj) | exact (I2 j Hj)].
Qed.

(* The table the routine of GuardPartMNew.v makes. *)
Theorem tree_new : forall M r cap, u32 r + 52 <= M32 -> tree_tab 0 r (mn_mem M r cap).
Proof.
  intros M r cap HB. pose proof (u32_range r) as Br.
  assert (E1 : u32 (add32 r 12) = u32 r + 12) by (apply add32_small; lia).
  assert (S0 : slot r 0 = u32 r).
  { rewrite (slot_lin 0 r 0); [lia | unfold arr_fits; lia | lia]. }
  exists Lf. unfold zero0, fld. rewrite S0. unfold mn_mem. rewrite E1. change (u32 40) with 40.
  cbn [holds nodes].
  split; [| split; [| split; [| split; [| split]]]].
  - rewrite !wout by lia. apply filled_word; lia.
  - apply perm_nil.
  - rewrite !wout by lia. apply filled_word; lia.
  - rewrite !wout by lia. apply filled_word; lia.
  - rewrite !wout by lia. apply filled_word; lia.
  - rewrite !wout by lia. apply filled_word; lia.
Qed.

Section Tab.

Variable N t : Z.
Hypothesis HB : arr_fits N t.

Theorem tree_tab_ok : forall c m, 0 <= c <= N -> tree_tab c t m ->
  tab_ok c t m
  /\ (forall i, 1 <= i <= c ->
        (Z.to_nat (fld m t (word m (u32 t + 16 * i + 40)) 48) < Z.to_nat (fld m t i 48))%nat
        /\ (Z.to_nat (fld m t (word m (u32 t + 16 * i + 44)) 48) < Z.to_nat (fld m t i 48))%nat).
Proof using HB.
  intros c m Hc (T & HT & PT & Z0 & K1 & K2 & Cn).
  assert (IT : ids_in c T).
  { intros i Hi. apply ones_in. exact (Permutation_in _ PT Hi). }
  assert (Sub : forall i, 1 <= i <= c -> exists l r,
            holds t m l (word m (u32 t + 16 * i + 40)) /\ holds t m r (word m (u32 t + 16 * i + 44))
            /\ fld m t i 48 = Z.max (hgt l) (hgt r) + 1 /\ ids_in c l /\ ids_in c r).
  { intros i Hi.
    assert (Hin : In i (nodes T)) by (apply (Permutation_in _ (Permutation_sym PT)); apply ones_in; exact Hi).
    destruct (sub_holds t m T _ HT i Hin) as (l & r & H1 & I1 & I2).
    cbn [holds hgt] in H1. destruct H1 as (_ & Hl & Hr & Hh).
    unfold fld in Hl, Hr. rewrite (slot_lin N t i HB ltac:(lia)) in Hl, Hr.
    exists l, r. split; [exact Hl |]. split; [exact Hr |]. split; [exact Hh |].
    split; intros j Hj; apply IT; [exact (I1 j Hj) | exact (I2 j Hj)]. }
  split; [split; [exact Cn | split] |].
  - intros i Hi. destruct (Z.eq_dec i 0) as [-> | Ni].
    + unfold fld in K1, K2. rewrite (slot_lin N t 0 HB ltac:(lia)) in K1, K2. rewrite K1, K2. lia.
    + destruct (Sub i ltac:(lia)) as (l & r & Hl & Hr & _ & Il & Ir).
      pose proof (root_in t m l _ c Hl Il ltac:(lia)). pose proof (root_in t m r _ c Hr Ir ltac:(lia)). lia.
  - pose proof (root_in t m T _ c HT IT ltac:(lia)). lia.
  - intros i Hi. destruct (Sub i Hi) as (l & r & Hl & Hr & Hh & _ & _).
    rewrite (root_hgt t m l _ Hl Z0), (root_hgt t m r _ Hr Z0), Hh.
    pose proof (hgt_nonneg l). pose proof (hgt_nonneg r). lia.
Qed.

Theorem tree_put : forall c m n k2 k3 k4 e key m2 r2,
  0 <= c -> c + 1 <= N -> tree_tab c t m ->
  ins_fun n m t (word m (u32 t + 24)) k2 k3 k4 e key = Some (m2, r2) ->
  tree_tab (c + 1) t (mstore m2 4 (u32 t + 24) r2)
  /\ word (mstore m2 4 (u32 t + 24) r2) (u32 t + 32) = word m (u32 t + 32).
Proof using HB.
  intros c m n k2 k3 k4 e key m2 r2 Hc0 Hc1 (T & HT & PT & Z0 & K1 & K2 & Cn) E.
  assert (HN : 0 <= N) by lia.
  pose proof (u32_range t) as Bt.
  assert (SN : N < M32) by (unfold arr_fits in HB; lia).
  assert (En : ins_n m t = c + 1).
  { unfold ins_n. rewrite Cn. unfold u32. rewrite (Z.mod_small c) by lia. change (1 mod M32) with 1.
    apply Z.mod_small. lia. }
  assert (ND : NoDup (nodes T)) by (apply (Permutation_NoDup (Permutation_sym PT)); apply ones_nodup).
  assert (IT : ids_in N T).
  { intros i Hi. apply (Permutation_in _ PT) in Hi. apply ones_in in Hi. lia. }
  assert (NcT : ~ In (ins_n m t) (nodes T)).
  { rewrite En. intros Hi. apply (Permutation_in _ PT) in Hi. apply ones_in in Hi. lia. }
  destruct (ins_holds N t HB HN n m T _ k2 k3 k4 e key m2 r2 Z0 HT ND IT ltac:(lia) NcT E)
    as (T' & H' & P' & Z' & C' & F').
  rewrite En in P', C', F'.
  assert (IT' : ids_in N T').
  { intros i Hi. apply (Permutation_in _ P') in Hi. destruct Hi as [<- | Hi]; [lia | exact (IT i Hi)]. }
  pose proof (root_in t m2 T' r2 N H' IT' HN) as Rr.
  set (M := mstore m2 4 (u32 t + 24) r2).
  assert (FM : forall i off, 0 <= i <= N -> off = 40 \/ off = 44 \/ off = 48 -> fld M t i off = fld m2 t i off).
  { intros i off Hi Ho. unfold fld, M. rewrite (slot_lin N t i HB Hi). apply wout.
    destruct Ho as [-> | [-> | ->]]; lia. }
  assert (N0 : ~ In 0 (nodes T)) by (intros Hi; specialize (IT 0 Hi); lia).
  split.
  - exists T'. split; [| split; [| split; [| split; [| split]]]].
    + apply (holds_same t m2 M T' r2); [unfold M; rewrite wat; apply Z.mod_small; lia | | exact H'].
      intros i off Hi Ho. apply FM; [specialize (IT' i Hi); lia | exact Ho].
    + apply (Permutation_trans P'). apply (Permutation_trans (l' := c + 1 :: ones c)).
      * apply perm_skip. exact PT.
      * apply ones_next. exact Hc0.
    + unfold zero0. rewrite FM by lia. exact Z'.
    + rewrite FM by lia. transitivity (fld m t 0 40); [| exact K1].
      apply (ins_own_fld N t HB HN m m2 (c + 1) (nodes T) F' ltac:(lia) IT 0 40 ltac:(lia) ltac:(lia) N0). lia.
    + rewrite FM by lia. transitivity (fld m t 0 44); [| exact K2].
      apply (ins_own_fld N t HB HN m m2 (c + 1) (nodes T) F' ltac:(lia) IT 0 44 ltac:(lia) ltac:(lia) N0). lia.
    + unfold M. rewrite wout by lia. exact C'.
  - unfold M. rewrite wout by lia. apply word_ext. intros z Hz. apply F'.
    unfold ins_own, own. intros [(j & Hj & Hzj) | [H | H]].
    + assert (Rj : 1 <= j <= N) by (destruct Hj as [<- | Hj]; [lia | exact (IT j Hj)]).
      rewrite (slot_lin N t j HB ltac:(lia)) in Hzj. lia.
    + lia.
    + rewrite (slot_lin N t (c + 1) HB ltac:(lia)) in H. lia.
Qed.

End Tab.

Print Assumptions tree_new.
Print Assumptions tree_tab_ok.
Print Assumptions tree_put.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* The count under the room, when there is room. *)
Lemma room_count : forall c t m, word m (u32 t + 28) = c -> ms_room m t = true -> 0 <= c /\ c + 1 <= ms_cap m t.
Proof.
  intros c t m Cn Hr. unfold ms_room, ms_count in Hr. rewrite Cn in Hr.
  pose proof (word_range m (u32 t + 28)) as Bc. rewrite Cn in Bc.
  pose proof (word_range m (u32 t + 32)) as Bk. fold (ms_cap m t) in Bk.
  apply Z.ltb_lt in Hr. unfold u32 in Hr. rewrite !Z.mod_small in Hr by lia. lia.
Qed.

Theorem msets_string_room_keeps : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    forall c, tree_tab c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
    ms_room (cmem s) (cloc s 0) = true ->
    tree_tab (c + 1) (cloc s 0) (cmem s') /\ ms_cap (cmem s') (cloc s 0) = ms_cap (cmem s) (cloc s 0)
    /\ cstk s' = [cloc s 0].
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d Or fuel s tr o He Hs s' Hs' c HT HB Hr.
  destruct (msets_string_state wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d Or fuel s tr o He Hs s' Hs')
    as (m2 & r2 & E & Em & Es).
  rewrite Hr in E, Em, Es.
  pose proof HT as HT0. destruct HT0 as (_ & _ & _ & _ & _ & _ & Cn).
  destruct (room_count c _ _ Cn Hr) as [Hc0 Hc1].
  destruct (tree_put _ _ HB c (cmem s) d _ _ _ _ _ m2 r2 Hc0 Hc1 HT E) as [T1 K1].
  rewrite Em. split; [exact T1 |]. split; [exact K1 | exact Es].
Qed.

Theorem msets_string_room_tree : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl mem c loc glo ev,
    tree_tab c (loc 0) mem -> arr_fits (ms_cap mem (loc 0)) (loc 0) -> ms_room mem (loc 0) = true ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [loc 0] /\ cglo s' = glo /\ cev s' = S ev
      /\ tree_tab (c + 1) (loc 0) (cmem s') /\ ms_cap (cmem s') (loc 0) = ms_cap mem (loc 0)
      /\ (forall a, ~ inblock (ms_cap mem (loc 0)) (loc 0) a -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl mem c loc glo ev HT HB Hr.
  pose proof HT as HT0. destruct HT0 as (_ & _ & _ & _ & _ & _ & Cn).
  destruct (room_count c _ _ Cn Hr) as [Hc0 Hc1].
  destruct (tree_tab_ok _ _ HB c mem ltac:(lia) HT) as [Tok Rk].
  assert (TR : tab_room c (loc 0) mem) by (split; [exact Tok | lia]).
  destruct (msets_string_room_runs wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl mem c
              (fun j => Z.to_nat (fld mem (loc 0) j 48)) loc glo ev TR HB Hr Rk)
    as (d & Or & fuel & tr & s' & He & Es & Eg & Ee & _ & Fr).
  destruct (msets_string_room_keeps wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d Or fuel _ tr _ He
              eq_refl s' eq_refl c HT HB Hr) as (T1 & K1 & _).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Es |]. split; [exact Eg |]. split; [exact Ee |].
  split; [exact T1 |]. split; [exact K1 | exact Fr].
Qed.

Print Assumptions msets_string_room_keeps.
Print Assumptions msets_string_room_tree.
