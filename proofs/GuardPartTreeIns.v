(* Almide trust spine — the insert routine keeps a tree a tree.

   GuardPartTreeBal.v shows the balancing routine leaves a tree of the same
   slots. Here the whole insertion (GuardPartInsState.v's `ins_fun`: down to
   an empty child, a new slot there, the balancing routine at every slot on
   the way back) is followed on the same reading:

     leaf_holds     the new slot holds the tree of one slot.
     up_holds       one step of the way back: the slot whose child is
                    replaced by the tree the step below left, then balanced.
     ins_holds      of a tree `T` at `x`, no slot twice, the slot the
                    routine takes next not in it: whatever `ins_fun` answers
                    holds A TREE of `T`'s slots and the new one at the slot
                    it returns, every height word the height; slot 0's height
                    word still 0; the count is the new slot's number; and no
                    byte changed but the three words of those slots, the
                    count, and the new slot's first word.

   NOT SAID: that the tree is balanced or ordered by its keys; which way the
   routine goes down (the comparison's answer is read as it stands). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartInsState GuardPartTree
  GuardPartTreeBal.
Import ListNotations.
Open Scope Z_scope.

Section Ins.

Variable N t : Z.
Hypothesis HB : arr_fits N t.
Hypothesis HN : 0 <= N.

(* The bytes an insertion of slot `c` under the slots `S` may change. *)
Definition ins_own (c : Z) (S : list Z) (z : Z) : Prop :=
  own t (c :: S) z \/ u32 t + 28 <= z < u32 t + 32 \/ slot t c + 36 <= z < slot t c + 40.

Lemma own_incl : forall (S S' : list Z) z, (forall i, In i S -> In i S') -> own t S z -> own t S' z.
Proof using.
  intros S S' z H Ho. unfold own in *. destruct Ho as (i & Hi & Hz). exists i. split; [exact (H i Hi) | exact Hz].
Qed.

Lemma ins_own_fld : forall m m' c S,
  (forall z, ~ ins_own c S z -> m' z = m z) -> 1 <= c <= N -> (forall j, In j S -> 1 <= j <= N) ->
  forall i off, 0 <= i <= N -> i <> c -> ~ In i S -> off = 40 \/ off = 44 \/ off = 48 ->
    fld m' t i off = fld m t i off.
Proof using HB HN.
  intros m m' c S F Hc HS i off Hi Nc NS Ho.
  unfold fld. apply word_ext. intros z Hz. apply F.
  rewrite (slot_lin N t i HB Hi) in Hz. pose proof (u32_range t) as Bt.
  unfold ins_own, own. intros [(j & Hj & Hzj) | [Hz2 | Hz2]].
  - assert (Rj : 1 <= j <= N) by (destruct Hj as [<- | Hj]; [exact Hc | exact (HS j Hj)]).
    rewrite (slot_lin N t j HB ltac:(lia)) in Hzj.
    assert (j = i) by (destruct Ho as [-> | [-> | ->]]; lia). subst j.
    destruct Hj as [E | Hj]; [apply Nc; symmetry; exact E | exact (NS Hj)].
  - destruct Ho as [-> | [-> | ->]]; lia.
  - rewrite (slot_lin N t c HB ltac:(lia)) in Hz2. destruct Ho as [-> | [-> | ->]]; lia.
Qed.

Lemma leaf_holds : forall m e,
  zero0 t m -> 1 <= ins_n m t <= N ->
  holds t (ins_leaf m t e) (Nd (ins_n m t) Lf Lf) (ins_n m t) /\ zero0 t (ins_leaf m t e)
  /\ word (ins_leaf m t e) (u32 t + 28) = ins_n m t
  /\ (forall z, ~ ins_own (ins_n m t) [] z -> ins_leaf m t e z = m z).
Proof using HB HN.
  intros m e Z0 Hc. unfold ins_leaf. cbv zeta. remember (ins_n m t) as c eqn:Ec. clear Ec.
  rewrite !u32_slot.
  pose proof (slot_lin N t c HB ltac:(lia)) as Sc. pose proof (slot_lin N t 0 HB ltac:(lia)) as S0.
  pose proof (u32_range t) as Bt.
  assert (SN : N < M32) by (unfold arr_fits in HB; lia).
  split; [| split; [| split]].
  - apply holds_nd.
    + cbn [holds]. unfold fld. rewrite wout by lia. rewrite wout by lia. rewrite wat. reflexivity.
    + cbn [holds]. unfold fld. rewrite wout by lia. rewrite wat. reflexivity.
    + unfold fld. rewrite wat. reflexivity.
  - unfold zero0, fld in *. rewrite S0 in *. rewrite Sc. rewrite !wout by lia. exact Z0.
  - rewrite Sc. rewrite !wout by lia. rewrite wat. apply Z.mod_small. lia.
  - intros z Hz. unfold ins_own, own in Hz.
    assert (H1 : ~ (u32 t + 28 <= z < u32 t + 28 + 4)) by (intros H; apply Hz; right; left; lia).
    assert (H2 : ~ (slot t c + 36 <= z < slot t c + 36 + 4)) by (intros H; apply Hz; right; right; lia).
    assert (H3 : ~ (slot t c + 40 <= z < slot t c + 40 + 4))
      by (intros H; apply Hz; left; exists c; split; [left; reflexivity | lia]).
    assert (H4 : ~ (slot t c + 44 <= z < slot t c + 44 + 4))
      by (intros H; apply Hz; left; exists c; split; [left; reflexivity | lia]).
    assert (H5 : ~ (slot t c + 48 <= z < slot t c + 48 + 4))
      by (intros H; apply Hz; left; exists c; split; [left; reflexivity | lia]).
    rewrite (stored_out _ _ _ _ _ H5), (stored_out _ _ _ _ _ H4), (stored_out _ _ _ _ _ H3),
      (stored_out _ _ _ _ _ H2), (stored_out _ _ _ _ _ H1). reflexivity.
Qed.

Lemma up_holds : forall m m2 x A B A' r2 c off other,
  (off = 40 /\ other = 44) \/ (off = 44 /\ other = 40) ->
  zero0 t m2 -> 1 <= x <= N -> 1 <= c <= N ->
  holds t m2 A' r2 -> holds t m B (fld m t x other) ->
  Permutation (nodes A') (c :: nodes A) ->
  NoDup (x :: c :: nodes A ++ nodes B) ->
  ids_in N A -> ids_in N B ->
  (forall z, ~ ins_own c (nodes A) z -> m2 z = m z) ->
  exists T',
    holds t (fst (bal_end (mstore m2 4 (slot t x + off) r2) t x)) T'
          (snd (bal_end (mstore m2 4 (slot t x + off) r2) t x))
    /\ Permutation (nodes T') (c :: x :: nodes A ++ nodes B)
    /\ zero0 t (fst (bal_end (mstore m2 4 (slot t x + off) r2) t x))
    /\ (forall z, ~ own t (c :: x :: nodes A ++ nodes B) z ->
          fst (bal_end (mstore m2 4 (slot t x + off) r2) t x) z = m2 z).
Proof using HB HN.
  intros m m2 x A B A' r2 c off other Hoff Z2 Hx Hc HA' HBm PA ND IA IB F.
  set (M := mstore m2 4 (slot t x + off) r2).
  assert (IA' : ids_in N A').
  { intros i Hi. apply (Permutation_in _ PA) in Hi. destruct Hi as [<- | Hi]; [exact Hc | exact (IA i Hi)]. }
  pose proof (root_in t m2 A' r2 N HA' IA' HN) as Rr.
  assert (SN : N < M32) by (unfold arr_fits in HB; pose proof (u32_range t); lia).
  pose proof ND as ND0.
  apply NoDup_cons_iff in ND. destruct ND as [NxAll ND].
  apply NoDup_cons_iff in ND. destruct ND as [NcAB ND]. apply nodup_app in ND. destruct ND as (NA & NB & DAB).
  assert (Nxc : x <> c) by (intros E; apply NxAll; left; symmetry; exact E).
  assert (NxA : ~ In x (nodes A)) by (intros H; apply NxAll; right; apply in_or_app; left; exact H).
  assert (NxB : ~ In x (nodes B)) by (intros H; apply NxAll; right; apply in_or_app; right; exact H).
  assert (NcB : ~ In c (nodes B)) by (intros H; apply NcAB; apply in_or_app; right; exact H).
  assert (Ooff : off = 40 \/ off = 44 \/ off = 48) by (destruct Hoff as [[-> _] | [-> _]]; tauto).
  assert (Ooth : other = 40 \/ other = 44 \/ other = 48) by (destruct Hoff as [[_ ->] | [_ ->]]; tauto).
  assert (Ne : off <> other) by (destruct Hoff as [[-> ->] | [-> ->]]; lia).
  assert (HB2 : holds t m2 B (fld m2 t x other)).
  { apply (holds_same t m m2 B (fld m t x other)); [| | exact HBm].
    - exact (ins_own_fld m m2 c (nodes A) F Hc IA x other ltac:(lia) Nxc NxA Ooth).
    - intros i o Hi Ho. apply (ins_own_fld m m2 c (nodes A) F Hc IA i o); [specialize (IB i Hi); lia | | | exact Ho].
      + intros ->. exact (NcB Hi).
      + intros H. exact (DAB i H Hi). }
  assert (FMx : fld M t x off = r2) by (apply fld_store_same; lia).
  assert (FM : forall j o, 0 <= j <= N -> j <> x \/ o <> off -> o = 40 \/ o = 44 \/ o = 48 ->
               fld M t j o = fld m2 t j o).
  { intros j o Hj Hne Ho. apply (fld_store_other N m2 t x off r2 j o HB ltac:(lia) Hj Ooff Ho).
    destruct Hne as [Hne | Hne];
      [left; intros E; apply Hne; symmetry; exact E | right; intros E; apply Hne; symmetry; exact E]. }
  assert (ZM : zero0 t M) by (unfold zero0; rewrite FM by lia; exact Z2).
  assert (NxA' : ~ In x (nodes A')).
  { intros H. apply (Permutation_in _ PA) in H. destruct H as [E | H]; [apply Nxc; symmetry; exact E | exact (NxA H)]. }
  assert (HA'M : holds t M A' (fld M t x off)).
  { apply (holds_same t m2 M A' r2); [exact FMx | | exact HA'].
    intros i o Hi Ho. apply FM; [specialize (IA' i Hi); lia | | exact Ho].
    left. intros ->. exact (NxA' Hi). }
  assert (HBM : holds t M B (fld M t x other)).
  { apply (holds_same t m2 M B (fld m2 t x other)); [| | exact HB2].
    - apply FM; [lia | right; intros E; apply Ne; symmetry; exact E | exact Ooth].
    - intros i o Hi Ho. apply FM; [specialize (IB i Hi); lia | | exact Ho].
      left. intros ->. exact (NxB Hi). }
  assert (PP : Permutation (x :: nodes A' ++ nodes B) (c :: x :: nodes A ++ nodes B)).
  { apply (Permutation_trans (l' := x :: c :: nodes A ++ nodes B)); [| apply perm_swap].
    apply perm_skip. apply (Permutation_app_tail (nodes B) PA). }
  assert (ND1 : NoDup (x :: nodes A' ++ nodes B)).
  { apply (Permutation_NoDup (l := x :: c :: nodes A ++ nodes B)); [| exact ND0].
    apply perm_skip. apply Permutation_sym. apply (Permutation_app_tail (nodes B) PA). }
  destruct Hoff as [[-> ->] | [-> ->]].
  - destruct (bal_holds N t HB HN M x A' B ZM Hx HA'M HBM ND1 IA' IB) as (T' & H1 & P1 & Z1 & F1).
    exists T'. split; [exact H1 |]. split; [exact (Permutation_trans P1 PP) |]. split; [exact Z1 |].
    intros z Hz. rewrite F1.
    + unfold M. apply stored_out. intros H. apply Hz. exists x. split; [right; left; reflexivity | lia].
    + intros Ho. apply Hz. revert Ho. apply own_incl. intros i Hi. exact (Permutation_in _ PP Hi).
  - assert (PP' : Permutation (x :: nodes B ++ nodes A') (c :: x :: nodes A ++ nodes B)).
    { apply (Permutation_trans (l' := x :: nodes A' ++ nodes B)); [| exact PP].
      apply perm_skip. apply Permutation_app_comm. }
    assert (ND2 : NoDup (x :: nodes B ++ nodes A')).
    { apply (Permutation_NoDup (l := x :: nodes A' ++ nodes B)); [| exact ND1].
      apply perm_skip. apply Permutation_app_comm. }
    destruct (bal_holds N t HB HN M x B A' ZM Hx HBM HA'M ND2 IB IA') as (T' & H1 & P1 & Z1 & F1).
    exists T'. split; [exact H1 |]. split; [exact (Permutation_trans P1 PP') |]. split; [exact Z1 |].
    intros z Hz. rewrite F1.
    + unfold M. apply stored_out. intros H. apply Hz. exists x. split; [right; left; reflexivity | lia].
    + intros Ho. apply Hz. revert Ho. apply own_incl. intros i Hi. exact (Permutation_in _ PP' Hi).
Qed.

Theorem ins_holds : forall n m T x k2 k3 k4 e key m' r,
  zero0 t m -> holds t m T x -> NoDup (nodes T) -> ids_in N T ->
  1 <= ins_n m t <= N -> ~ In (ins_n m t) (nodes T) ->
  ins_fun n m t x k2 k3 k4 e key = Some (m', r) ->
  exists T',
    holds t m' T' r
    /\ Permutation (nodes T') (ins_n m t :: nodes T)
    /\ zero0 t m'
    /\ word m' (u32 t + 28) = ins_n m t
    /\ (forall z, ~ ins_own (ins_n m t) (nodes T) z -> m' z = m z).
Proof using HB HN.
  induction n as [|n IH]; intros m T x k2 k3 k4 e key m' r Z0 HT ND IT Hc Nc E; [discriminate E |].
  cbn [ins_fun] in E.
  destruct T as [|i L R].
  - cbn [holds] in HT. subst x. change (u32 0 =? 0) with true in E. cbv iota in E. injection E as <- <-.
    destruct (leaf_holds m e Z0 Hc) as (H1 & Z1 & C1 & F1).
    exists (Nd (ins_n m t) Lf Lf). split; [exact H1 |]. split; [apply Permutation_refl |].
    split; [exact Z1 |]. split; [exact C1 | exact F1].
  - cbn [holds] in HT. destruct HT as (-> & HL & HR & Hh).
    assert (Hi : 1 <= i <= N) by (apply IT; cbn [nodes]; left; reflexivity).
    assert (Ui : (u32 i =? 0) = false).
    { apply Z.eqb_neq. unfold u32 at 1. rewrite Z.mod_small; [lia |].
      unfold arr_fits in HB. pose proof (u32_range t). lia. }
    rewrite Ui in E. rewrite !u32_slot in E.
    assert (IL : ids_in N L) by (intros j Hj; apply IT; cbn [nodes]; right; apply in_or_app; left; exact Hj).
    assert (IR : ids_in N R) by (intros j Hj; apply IT; cbn [nodes]; right; apply in_or_app; right; exact Hj).
    cbn [nodes] in ND, Nc. pose proof ND as ND0.
    apply NoDup_cons_iff in ND. destruct ND as [_ ND]. apply nodup_app in ND. destruct ND as (NL & NR & DLR).
    assert (NcL : ~ In (ins_n m t) (nodes L)) by (intros H; apply Nc; right; apply in_or_app; left; exact H).
    assert (NcR : ~ In (ins_n m t) (nodes R)) by (intros H; apply Nc; right; apply in_or_app; right; exact H).
    assert (NDx : NoDup (i :: ins_n m t :: nodes L ++ nodes R)).
    { apply (Permutation_NoDup (perm_swap _ _ _)). constructor; [exact Nc | exact ND0]. }
    assert (IAll : forall j, In j (ins_n m t :: i :: nodes L ++ nodes R) -> 1 <= j <= N).
    { intros j [<- | [<- | Hj]]; [exact Hc | exact Hi |].
      apply in_app_or in Hj. destruct Hj as [Hj | Hj]; [exact (IL j Hj) | exact (IR j Hj)]. }
    pose proof (u32_range t) as Bt.
    match type of E with context [if ?cnd then 40 else 44] => destruct cnd end.
    + destruct (ins_fun n m t (word m (slot t i + 40)) k2 k3 k4 e key) as [[m2 r2]|] eqn:E2; [| discriminate E].
      injection E as E. change (word m (slot t i + 40)) with (fld m t i 40) in E2.
      destruct (IH m L (fld m t i 40) k2 k3 k4 e key m2 r2 Z0 HL NL IL Hc NcL E2) as (L' & HL' & PL & Z2 & C2 & F2).
      destruct (up_holds m m2 i L R L' r2 (ins_n m t) 40 44 ltac:(left; split; reflexivity)
                  Z2 Hi Hc HL' HR PL NDx IL IR F2) as (T' & H3 & P3 & Z3 & F3).
      rewrite E in H3, Z3, F3. cbn [fst snd] in H3, Z3, F3.
      exists T'. split; [exact H3 |]. split; [exact P3 |]. split; [exact Z3 |]. split.
      * rewrite <- C2. apply word_ext. intros z Hz. apply F3. unfold own. intros (j & Hj & Hzj).
        pose proof (IAll j Hj) as Rj. rewrite (slot_lin N t j HB ltac:(lia)) in Hzj. lia.
      * intros z Hz. rewrite F3; [apply F2 |].
        -- intros Ho. apply Hz. destruct Ho as [Ho | Ho]; [left | right; exact Ho]. revert Ho. apply own_incl.
           intros j [<- | Hj]; [left; reflexivity | right; cbn [nodes]; right; apply in_or_app; left; exact Hj].
        -- intros Ho. apply Hz. left. exact Ho.
    + destruct (ins_fun n m t (word m (slot t i + 44)) k2 k3 k4 e key) as [[m2 r2]|] eqn:E2; [| discriminate E].
      injection E as E. change (word m (slot t i + 44)) with (fld m t i 44) in E2.
      destruct (IH m R (fld m t i 44) k2 k3 k4 e key m2 r2 Z0 HR NR IR Hc NcR E2) as (R' & HR' & PR & Z2 & C2 & F2).
      assert (NDy : NoDup (i :: ins_n m t :: nodes R ++ nodes L)).
      { apply (Permutation_NoDup (l := i :: ins_n m t :: nodes L ++ nodes R)); [| exact NDx].
        apply perm_skip. apply perm_skip. apply Permutation_app_comm. }
      destruct (up_holds m m2 i R L R' r2 (ins_n m t) 44 40 ltac:(right; split; reflexivity)
                  Z2 Hi Hc HR' HL PR NDy IR IL F2) as (T' & H3 & P3 & Z3 & F3).
      rewrite E in H3, Z3, F3. cbn [fst snd] in H3, Z3, F3.
      assert (Sw : forall j, In j (ins_n m t :: i :: nodes R ++ nodes L) ->
                             In j (ins_n m t :: i :: nodes L ++ nodes R)).
      { intros j [<- | [<- | Hj]]; [left; reflexivity | right; left; reflexivity |].
        right. right. apply in_app_or in Hj. apply in_or_app. tauto. }
      exists T'. split; [exact H3 |]. split; [| split; [exact Z3 |]; split].
      * apply (Permutation_trans P3). cbn [nodes]. apply perm_skip. apply perm_skip. apply Permutation_app_comm.
      * rewrite <- C2. apply word_ext. intros z Hz. apply F3. unfold own. intros (j & Hj & Hzj).
        pose proof (IAll j (Sw j Hj)) as Rj. rewrite (slot_lin N t j HB ltac:(lia)) in Hzj. lia.
      * intros z Hz. rewrite F3; [apply F2 |].
        -- intros Ho. apply Hz. destruct Ho as [Ho | Ho]; [left | right; exact Ho]. revert Ho. apply own_incl.
           intros j [<- | Hj]; [left; reflexivity | right; cbn [nodes]; right; apply in_or_app; right; exact Hj].
        -- intros Ho. apply Hz. left. revert Ho. apply own_incl. exact Sw.
Qed.

End Ins.

Print Assumptions leaf_holds.
Print Assumptions up_holds.
Print Assumptions ins_holds.
