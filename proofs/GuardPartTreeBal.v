(* Almide trust spine — the balancing routine keeps a tree a tree.

   GuardPartTree.v reads the keyed table's slots as a tree and shows the two
   rotations leave the rotated tree. Here the routine that balances a slot
   (GuardPartBal.v; what it leaves, as a pair: GuardPartInsState.v's
   `bal_end`) is followed on that reading:

     bal_m1_holds   the routine first writes the slot's height: the slot,
                    whose two children hold trees, then holds the tree of the
                    two -- whatever its height word was.
     bal_of_val     the difference of heights the routine decides by is the
                    difference of the two subtrees' heights.
     bal_holds      so, of a slot `x` whose two children hold trees `L` and
                    `R`, no slot twice: what the routine leaves holds A TREE
                    of the same slots at the slot it returns -- `x` itself,
                    or after one or two rotations -- with every height word
                    the height; slot 0's height word still 0; and no byte
                    changed but the three words (two children, the height)
                    of those slots.

   NOT SAID: that the tree it leaves is balanced (it is, when the two were
   and differ by at most two: not shown, and not needed for what follows);
   that it is ordered by its keys. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartInsState GuardPartTree.
Import ListNotations.
Open Scope Z_scope.

(* Two lists of the same numbers, each as often. *)
Ltac perm :=
  apply (Permutation_count_occ Z.eq_dec); intros ?a; cbn [nodes app];
  repeat (rewrite count_occ_app || (progress cbn [count_occ])); repeat (destruct (Z.eq_dec _ _)); lia.

(* ── the routines' numbers, as words of slots ── *)

Lemma hgt3_fld : forall m t i, hgt3 m t i = fld m t (fld m t i 40) 48.
Proof. intros m t i. unfold hgt3, fld. rewrite slot'_eq, !u32_slot. reflexivity. Qed.

Lemma hgt4_fld : forall m t i, hgt4 m t i = fld m t (fld m t i 44) 48.
Proof. intros m t i. unfold hgt4, fld. rewrite slot'_eq, !u32_slot. reflexivity. Qed.

Lemma kid_fld : forall off m t x, kid off m t x = fld (bal_m1 m t x) t x off.
Proof. intros off m t x. unfold kid, fld. rewrite u32_slot. reflexivity. Qed.

Lemma rot_y_fld : forall a m t x, rot_y a m t x = fld m t x a.
Proof. intros a m t x. unfold rot_y, fld. rewrite u32_slot. reflexivity. Qed.

Lemma s32_diff : forall d, - H31 <= d < H31 -> s32 (d mod M32) = d.
Proof.
  intros d Hd. unfold s32. rewrite Z.mod_mod by (unfold M32; lia).
  rewrite Zplus_mod_idemp_l. rewrite Z.mod_small by (unfold H31, M32 in *; lia). lia.
Qed.

(* A store of one word of a slot, read at a word of a slot. *)
Lemma fld_store_same : forall m t i off v,
  0 <= v < M32 -> fld (mstore m 4 (slot t i + off) v) t i off = v.
Proof. intros m t i off v Hv. unfold fld. rewrite wat. apply Z.mod_small. exact Hv. Qed.

Lemma fld_store_other : forall N m t i off v j off',
  arr_fits N t -> 0 <= i <= N -> 0 <= j <= N ->
  off = 40 \/ off = 44 \/ off = 48 -> off' = 40 \/ off' = 44 \/ off' = 48 -> i <> j \/ off <> off' ->
  fld (mstore m 4 (slot t i + off) v) t j off' = fld m t j off'.
Proof.
  intros N m t i off v j off' HB Hi Hj Ho Ho' Hne. unfold fld. apply wout.
  rewrite (slot_lin N t i HB Hi), (slot_lin N t j HB Hj). lia.
Qed.

Section Bal.

Variable N t : Z.
Hypothesis HB : arr_fits N t.
Hypothesis HN : 0 <= N.

Lemma n_small : N + 2 < H31.
Proof using HB. unfold arr_fits in HB. pose proof (u32_range t). unfold M32, H31 in *. lia. Qed.

(* The slot's height written: it holds the tree of its two children's. *)
Lemma bal_m1_holds : forall m x L R,
  zero0 t m -> 1 <= x <= N ->
  holds t m L (fld m t x 40) -> holds t m R (fld m t x 44) ->
  NoDup (x :: nodes L ++ nodes R) -> ids_in N L -> ids_in N R ->
  let m1 := bal_m1 m t x in
  holds t m1 (Nd x L R) x /\ zero0 t m1
  /\ fld m1 t x 40 = fld m t x 40 /\ fld m1 t x 44 = fld m t x 44
  /\ (forall i off, 0 <= i <= N -> i <> x -> off = 40 \/ off = 44 \/ off = 48 -> fld m1 t i off = fld m t i off).
Proof using HB HN.
  intros m x L R Z0 Hx HL HR Hnd IL IR m1.
  pose proof n_small as SN.
  apply NoDup_cons_iff in Hnd. destruct Hnd as [Nx Hnd]. apply nodup_app in Hnd. destruct Hnd as (NL & NR & DLR).
  rewrite in_app_iff in Nx.
  pose proof (hgt_nonneg L) as PL. pose proof (hgt_nonneg R) as PR.
  pose proof (hgt_small L N NL IL HN) as SL. pose proof (hgt_small R N NR IR HN) as SR.
  assert (Eh : height_of m t x = Z.max (hgt L) (hgt R) + 1)
    by (apply (height_calc N t m x L R HB Z0 HL HR); unfold M32, H31 in *; lia).
  assert (Em : m1 = mstore m 4 (slot t x + 48) (height_of m t x))
    by (unfold m1, bal_m1; rewrite u32_slot; reflexivity).
  assert (F : forall i off, 0 <= i <= N -> i <> x -> off = 40 \/ off = 44 \/ off = 48 ->
              fld m1 t i off = fld m t i off).
  { intros i off Hi Hne Ho. rewrite Em.
    apply (fld_store_other N m t x 48 _ i off HB ltac:(lia) Hi ltac:(lia) Ho). left. lia. }
  assert (F40 : fld m1 t x 40 = fld m t x 40).
  { rewrite Em. apply (fld_store_other N m t x 48 _ x 40 HB ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia)). right. lia. }
  assert (F44 : fld m1 t x 44 = fld m t x 44).
  { rewrite Em. apply (fld_store_other N m t x 48 _ x 44 HB ltac:(lia) ltac:(lia) ltac:(lia) ltac:(lia)). right. lia. }
  assert (Z0' : zero0 t m1) by (unfold zero0; rewrite F by lia; exact Z0).
  split; [| split; [exact Z0' | split; [exact F40 | split; [exact F44 | exact F]]]].
  apply holds_nd.
  - rewrite F40. apply (holds_ext t m m1); [| exact HL]. intros i Hi.
    assert (Ri : 1 <= i <= N) by exact (IL i Hi).
    repeat split; apply F; try lia; intros ->; tauto.
  - rewrite F44. apply (holds_ext t m m1); [| exact HR]. intros i Hi.
    assert (Ri : 1 <= i <= N) by exact (IR i Hi).
    repeat split; apply F; try lia; intros ->; tauto.
  - rewrite Em. rewrite fld_store_same by (rewrite Eh; unfold M32, H31 in *; lia). exact Eh.
Qed.

(* The difference the routine decides by. *)
Lemma bal_of_val : forall m x L R,
  zero0 t m -> holds t m L (fld m t x 40) -> holds t m R (fld m t x 44) ->
  0 <= hgt L <= N -> 0 <= hgt R <= N ->
  s32 (bal_of m t x) = hgt L - hgt R.
Proof using HB HN.
  intros m x L R Z0 HL HR BL BR. pose proof n_small as SN.
  unfold bal_of. rewrite hgt3_fld, hgt4_fld.
  rewrite (root_hgt t m L _ HL Z0), (root_hgt t m R _ HR Z0).
  assert (UL : u32 (hgt L) = hgt L) by (unfold u32; apply Z.mod_small; unfold M32, H31 in *; lia).
  assert (UR : u32 (hgt R) = hgt R) by (unfold u32; apply Z.mod_small; unfold M32, H31 in *; lia).
  rewrite UL, UR. apply s32_diff. lia.
Qed.

Lemma holds_nd_inv : forall m T i l r x,
  T = Nd i l r -> holds t m T x ->
  x = i /\ holds t m l (fld m t i 40) /\ holds t m r (fld m t i 44) /\ fld m t i 48 = hgt (Nd i l r).
Proof using. intros m T i l r x -> H. exact H. Qed.

Lemma nd_ne : forall (l : list Z) a i, NoDup (a :: l) -> In i l -> i <> a.
Proof using. intros l a i H Hi ->. apply NoDup_cons_iff in H. tauto. Qed.

(* A tree's words in a memory that agrees on its slots' words. *)
Lemma holds_same : forall m m' T x x',
  x' = x -> (forall i off, In i (nodes T) -> off = 40 \/ off = 44 \/ off = 48 -> fld m' t i off = fld m t i off) ->
  holds t m T x -> holds t m' T x'.
Proof using.
  intros m m' T x x' -> F H. apply (holds_ext t m m'); [| exact H].
  intros i Hi. repeat split; apply F; try exact Hi; lia.
Qed.

(* The slots' own words: the bytes a rotation may change lie in them. *)
Definition own (S : list Z) (b : Z) : Prop := exists i, In i S /\ slot t i + 40 <= b < slot t i + 52.

Lemma rot_bytes : forall a b m x y S z,
  (a = 40 /\ b = 44) \/ (a = 44 /\ b = 40) -> rot_y a m t x = y -> In x S -> In y S -> ~ own S z ->
  rot_mem a b m t x z = m z.
Proof using.
  intros a b m x y S z Hab Hy Ix Iy Hz.
  assert (Nx : ~ (slot t x + 40 <= z < slot t x + 52)) by (intros H; apply Hz; exists x; split; assumption).
  assert (Ny : ~ (slot t y + 40 <= z < slot t y + 52)) by (intros H; apply Hz; exists y; split; assumption).
  apply rot_frame; rewrite ?Hy, ?u32_slot; destruct Hab as [[-> ->] | [-> ->]]; lia.
Qed.

(* A word of a slot outside the set: its bytes are none of the set's. *)
Lemma own_fld : forall m m' S,
  (forall z, ~ own S z -> m' z = m z) ->
  forall i off, 0 <= i <= N -> (forall j, In j S -> 1 <= j <= N) -> ~ In i S -> off = 40 \/ off = 44 \/ off = 48 ->
    fld m' t i off = fld m t i off.
Proof using HB.
  intros m m' S Hf i off Hi HS Hni Ho. unfold fld. symmetry. apply word_ext. intros z Hz. symmetry. apply Hf.
  intros (j & Hj & Hr). specialize (HS j Hj).
  rewrite (slot_lin N t i HB Hi) in Hz. rewrite (slot_lin N t j HB ltac:(lia)) in Hr.
  assert (i <> j) by (intros ->; exact (Hni Hj)). lia.
Qed.

Theorem bal_holds : forall m x L R,
  zero0 t m -> 1 <= x <= N ->
  holds t m L (fld m t x 40) -> holds t m R (fld m t x 44) ->
  NoDup (x :: nodes L ++ nodes R) -> ids_in N L -> ids_in N R ->
  exists T',
    holds t (fst (bal_end m t x)) T' (snd (bal_end m t x))
    /\ Permutation (nodes T') (x :: nodes L ++ nodes R)
    /\ zero0 t (fst (bal_end m t x))
    /\ (forall z, ~ own (x :: nodes L ++ nodes R) z -> fst (bal_end m t x) z = m z).
Proof using HB HN.
  intros m x L R Z0 Hx HL HR Hnd IL IR.
  pose proof n_small as SN.
  destruct (bal_m1_holds m x L R Z0 Hx HL HR Hnd IL IR) as (H1 & Z1 & F40 & F44 & F1).
  set (m1 := bal_m1 m t x) in *.
  pose proof Hnd as Hnd0.
  apply NoDup_cons_iff in Hnd. destruct Hnd as [Nx Hnd]. apply nodup_app in Hnd. destruct Hnd as (NL & NR & DLR).
  pose proof (hgt_nonneg L) as PL. pose proof (hgt_nonneg R) as PR.
  pose proof (hgt_small L N NL IL HN) as SL. pose proof (hgt_small R N NR IR HN) as SR.
  destruct (holds_nd_inv m1 _ x L R x eq_refl H1) as (_ & HL1 & HR1 & _).
  pose proof (bal_of_val m1 x L R Z1 HL1 HR1 ltac:(lia) ltac:(lia)) as Ed.
  (* the byte the height is written at is the slot's own *)
  assert (B1 : forall z, ~ own (x :: nodes L ++ nodes R) z -> m1 z = m z).
  { intros z Hz. unfold m1, bal_m1. rewrite u32_slot. apply stored_out.
    intros H. apply Hz. exists x. split; [left; reflexivity | lia]. }
  assert (IS : forall j, In j (x :: nodes L ++ nodes R) -> 1 <= j <= N).
  { intros j [<- | Hj]; [exact Hx |]. apply in_app_or in Hj. destruct Hj as [Hj | Hj]; [exact (IL j Hj) | exact (IR j Hj)]. }
  unfold bal_end. cbv zeta. fold m1.
  unfold heavy_l, heavy_r. fold m1. rewrite Ed.
  change (s32 1) with 1. change (s32 4294967295) with (-1).
  destruct (1 <? hgt L - hgt R) eqn:E1.
  - (* higher on the left *)
    apply Z.ltb_lt in E1.
    destruct L as [|y A B]; [cbn [hgt] in E1; lia |].
    destruct (holds_nd_inv m1 _ y A B _ eq_refl HL1) as (Ey & HA & HBt & _).
    assert (Hy : 1 <= y <= N) by (apply IL; cbn [nodes In]; left; reflexivity).
    assert (IA : ids_in N A) by (intros i Hi; apply IL; cbn [nodes In]; right; apply in_or_app; left; exact Hi).
    assert (IBt : ids_in N B) by (intros i Hi; apply IL; cbn [nodes In]; right; apply in_or_app; right; exact Hi).
    cbn [nodes] in NL. pose proof NL as NL0.
    apply NoDup_cons_iff in NL. destruct NL as [Ny NL]. apply nodup_app in NL. destruct NL as (NA & NBt & DAB).
    pose proof (hgt_nonneg A) as PA. pose proof (hgt_nonneg B) as PB.
    pose proof (hgt_small A N NA IA HN) as SA. pose proof (hgt_small B N NBt IBt HN) as SBt.
    rewrite !kid_fld. fold m1. rewrite Ey.
    unfold lean_l. fold m1. rewrite !kid_fld. fold m1. rewrite Ey.
    rewrite hgt3_fld, hgt4_fld. rewrite (root_hgt t m1 A _ HA Z1), (root_hgt t m1 B _ HBt Z1).
    assert (UA : u32 (hgt A) = hgt A) by (unfold u32; apply Z.mod_small; unfold M32, H31 in *; lia).
    assert (UB : u32 (hgt B) = hgt B) by (unfold u32; apply Z.mod_small; unfold M32, H31 in *; lia).
    rewrite UA, UB.
    destruct (hgt A <? hgt B) eqn:E2.
    + (* the child leans right: it is turned left first *)
      apply Z.ltb_lt in E2.
      destruct B as [|z B1t B2t]; [cbn [hgt] in E2; lia |].
      destruct (holds_nd_inv m1 _ z B1t B2t _ eq_refl HBt) as (Ez & HB1 & HB2 & _).
      assert (Hz : 1 <= z <= N) by (apply IBt; cbn [nodes In]; left; reflexivity).
      assert (IB1 : ids_in N B1t) by (intros i Hi; apply IBt; cbn [nodes In]; right; apply in_or_app; left; exact Hi).
      assert (IB2 : ids_in N B2t) by (intros i Hi; apply IBt; cbn [nodes In]; right; apply in_or_app; right; exact Hi).
      destruct (rot_left_holds N t m1 HB HN Z1 y z A B1t B2t Hy Hz Ez HA HB1 HB2
                  ltac:(apply (Permutation_NoDup (l := nodes (Nd y A (Nd z B1t B2t)))); [perm | exact NL0])
                  IA IB1 IB2) as (Ry & H2 & Z2 & F2).
      set (m2 := rot_mem 44 40 m1 t y) in *.
      rewrite Ry, u32_slot.
      set (M := mstore m2 4 (slot t x + 40) z).
      assert (Nall : NoDup (x :: z :: (y :: nodes A ++ nodes B1t) ++ nodes B2t ++ nodes R)).
      { apply (Permutation_NoDup (l := x :: nodes (Nd y A (Nd z B1t B2t)) ++ nodes R)); [perm | exact Hnd0]. }
      assert (Nxz : x <> z) by (intros E; apply (nd_ne _ x z Nall); [left; reflexivity | symmetry; exact E]).
      assert (Nxy : x <> y).
      { intros E. apply (nd_ne _ x y Nall); [right; left; reflexivity | symmetry; exact E]. }
      assert (FMx : fld M t x 40 = z) by (apply fld_store_same; unfold M32, H31 in *; lia).
      assert (FM : forall j off, 0 <= j <= N -> j <> x \/ off <> 40 -> off = 40 \/ off = 44 \/ off = 48 ->
                   fld M t j off = fld m2 t j off).
      { intros j off Hj Hne Ho.
        apply (fld_store_other N m2 t x 40 z j off HB ltac:(lia) Hj ltac:(lia) Ho).
        destruct Hne as [Hne | Hne]; [left; intros E; apply Hne; symmetry; exact E | right; intros E; apply Hne; symmetry; exact E]. }
      destruct (holds_nd_inv m2 _ z (Nd y A B1t) B2t _ eq_refl H2) as (_ & H2l & H2r & _).
      assert (ZM : zero0 t M) by (unfold zero0; rewrite FM by lia; exact Z2).
      assert (IYA : ids_in N (Nd y A B1t)).
      { intros i Hi. cbn [nodes In] in Hi. destruct Hi as [<- | Hi]; [exact Hy |].
        apply in_app_or in Hi. destruct Hi as [Hi | Hi]; [exact (IA i Hi) | exact (IB1 i Hi)]. }
      assert (HlM : holds t M (Nd y A B1t) (fld M t z 40)).
      { apply (holds_same m2 M _ (fld m2 t z 40)); [apply FM; lia | | exact H2l].
        intros i off Hi Ho. apply FM; [specialize (IYA i Hi); lia | | exact Ho].
        left. apply (nd_ne _ x i Nall). right. apply in_or_app. left. exact Hi. }
      assert (HrM : holds t M B2t (fld M t z 44)).
      { apply (holds_same m2 M _ (fld m2 t z 44)); [apply FM; lia | | exact H2r].
        intros i off Hi Ho. apply FM; [specialize (IB2 i Hi); lia | | exact Ho].
        left. apply (nd_ne _ x i Nall). right. apply in_or_app. right. apply in_or_app. left. exact Hi. }
      assert (HRM : holds t M R (fld M t x 44)).
      { apply (holds_same m1 M _ (fld m1 t x 44)).
        - rewrite FM by lia. apply F2; lia.
        - intros i off Hi Ho. assert (Ri : 1 <= i <= N) by exact (IR i Hi).
          assert (Ii : In i ((y :: nodes A ++ nodes B1t) ++ nodes B2t ++ nodes R))
            by (apply in_or_app; right; apply in_or_app; right; exact Hi).
          rewrite FM; [| lia | left; apply (nd_ne _ x i Nall); right; exact Ii | exact Ho].
          apply F2; [lia | | | exact Ho].
          + intros ->. apply (DLR y); [cbn [nodes In]; left; reflexivity | exact Hi].
          + intros ->. apply (DLR z); [cbn [nodes In]; right; apply in_or_app; right; left; reflexivity | exact Hi].
        - exact HR1. }
      destruct (rot_right_holds N t M HB HN ZM x z (Nd y A B1t) B2t R Hx Hz FMx HlM HrM HRM Nall IYA IB2 IR)
        as (Rz & H3 & Z3 & F3).
      exists (Nd z (Nd y A B1t) (Nd x B2t R)). cbn [fst snd]. rewrite Rz.
      split; [exact H3 |]. split; [perm |]. split; [exact Z3 |].
      intros b Hb.
      rewrite (rot_bytes 40 44 M x z (x :: nodes (Nd y A (Nd z B1t B2t)) ++ nodes R) b
                 ltac:(left; split; reflexivity) Rz ltac:(left; reflexivity)
                 ltac:(right; apply in_or_app; left; cbn [nodes In]; right; apply in_or_app; right; left; reflexivity) Hb).
      unfold M. rewrite stored_out
        by (intros H; apply Hb; exists x; split; [left; reflexivity | lia]).
      unfold m2.
      rewrite (rot_bytes 44 40 m1 y z (x :: nodes (Nd y A (Nd z B1t B2t)) ++ nodes R) b
                 ltac:(right; split; reflexivity) Ry
                 ltac:(right; apply in_or_app; left; cbn [nodes In]; left; reflexivity)
                 ltac:(right; apply in_or_app; left; cbn [nodes In]; right; apply in_or_app; right; left; reflexivity) Hb).
      exact (B1 b Hb).
    + (* one turn *)
      assert (Nall : NoDup (x :: y :: nodes A ++ nodes B ++ nodes R)).
      { apply (Permutation_NoDup (l := x :: nodes (Nd y A B) ++ nodes R)); [perm | exact Hnd0]. }
      destruct (rot_right_holds N t m1 HB HN Z1 x y A B R Hx Hy Ey HA HBt HR1 Nall IA IBt IR)
        as (Ryx & H3 & Z3 & F3).
      exists (Nd y A (Nd x B R)). cbn [fst snd]. rewrite Ryx.
      split; [exact H3 |]. split; [perm |]. split; [exact Z3 |].
      intros b Hb.
      rewrite (rot_bytes 40 44 m1 x y (x :: nodes (Nd y A B) ++ nodes R) b
                 ltac:(left; split; reflexivity) Ryx ltac:(left; reflexivity)
                 ltac:(right; apply in_or_app; left; cbn [nodes In]; left; reflexivity) Hb).
      exact (B1 b Hb).
  - destruct (hgt L - hgt R <? -1) eqn:E3.
    + (* higher on the right *)
      apply Z.ltb_lt in E3.
      destruct R as [|y A B]; [cbn [hgt] in E3; lia |].
      destruct (holds_nd_inv m1 _ y A B _ eq_refl HR1) as (Ey & HA & HBt & _).
      assert (Hy : 1 <= y <= N) by (apply IR; cbn [nodes In]; left; reflexivity).
      assert (IA : ids_in N A) by (intros i Hi; apply IR; cbn [nodes In]; right; apply in_or_app; left; exact Hi).
      assert (IBt : ids_in N B) by (intros i Hi; apply IR; cbn [nodes In]; right; apply in_or_app; right; exact Hi).
      cbn [nodes] in NR. pose proof NR as NR0.
      apply NoDup_cons_iff in NR. destruct NR as [Ny NR]. apply nodup_app in NR. destruct NR as (NA & NBt & DAB).
      pose proof (hgt_nonneg A) as PA. pose proof (hgt_nonneg B) as PB.
      pose proof (hgt_small A N NA IA HN) as SA. pose proof (hgt_small B N NBt IBt HN) as SBt.
      rewrite !kid_fld. fold m1. rewrite Ey.
      unfold lean_r. fold m1. rewrite !kid_fld. fold m1. rewrite Ey.
      rewrite hgt3_fld, hgt4_fld. rewrite (root_hgt t m1 A _ HA Z1), (root_hgt t m1 B _ HBt Z1).
      assert (UA : u32 (hgt A) = hgt A) by (unfold u32; apply Z.mod_small; unfold M32, H31 in *; lia).
      assert (UB : u32 (hgt B) = hgt B) by (unfold u32; apply Z.mod_small; unfold M32, H31 in *; lia).
      rewrite UA, UB.
      destruct (hgt B <? hgt A) eqn:E4.
      * (* the child leans left: it is turned right first *)
        apply Z.ltb_lt in E4.
        destruct A as [|z A1 A2]; [cbn [hgt] in E4; lia |].
        destruct (holds_nd_inv m1 _ z A1 A2 _ eq_refl HA) as (Ez & HA1 & HA2 & _).
        assert (Hz : 1 <= z <= N) by (apply IA; cbn [nodes In]; left; reflexivity).
        assert (IA1 : ids_in N A1) by (intros i Hi; apply IA; cbn [nodes In]; right; apply in_or_app; left; exact Hi).
        assert (IA2 : ids_in N A2) by (intros i Hi; apply IA; cbn [nodes In]; right; apply in_or_app; right; exact Hi).
        destruct (rot_right_holds N t m1 HB HN Z1 y z A1 A2 B Hy Hz Ez HA1 HA2 HBt
                    ltac:(apply (Permutation_NoDup (l := nodes (Nd y (Nd z A1 A2) B))); [perm | exact NR0])
                    IA1 IA2 IBt) as (Ry & H2 & Z2 & F2).
        set (m2 := rot_mem 40 44 m1 t y) in *.
        rewrite Ry, u32_slot.
        set (M := mstore m2 4 (slot t x + 44) z).
        assert (Nall : NoDup (x :: z :: nodes L ++ nodes A1 ++ (y :: nodes A2 ++ nodes B))).
        { apply (Permutation_NoDup (l := x :: nodes L ++ nodes (Nd y (Nd z A1 A2) B))); [perm | exact Hnd0]. }
        assert (Nxz : x <> z) by (intros E; apply (nd_ne _ x z Nall); [left; reflexivity | symmetry; exact E]).
        assert (Nxy : x <> y).
        { intros E. apply (nd_ne _ x y Nall); [| symmetry; exact E].
          right. apply in_or_app. right. apply in_or_app. right. left. reflexivity. }
        assert (FMx : fld M t x 44 = z) by (apply fld_store_same; unfold M32, H31 in *; lia).
        assert (FM : forall j off, 0 <= j <= N -> j <> x \/ off <> 44 -> off = 40 \/ off = 44 \/ off = 48 ->
                     fld M t j off = fld m2 t j off).
        { intros j off Hj Hne Ho.
          apply (fld_store_other N m2 t x 44 z j off HB ltac:(lia) Hj ltac:(lia) Ho).
          destruct Hne as [Hne | Hne]; [left; intros E; apply Hne; symmetry; exact E | right; intros E; apply Hne; symmetry; exact E]. }
        destruct (holds_nd_inv m2 _ z A1 (Nd y A2 B) _ eq_refl H2) as (_ & H2l & H2r & _).
        assert (ZM : zero0 t M) by (unfold zero0; rewrite FM by lia; exact Z2).
        assert (IYB : ids_in N (Nd y A2 B)).
        { intros i Hi. cbn [nodes In] in Hi. destruct Hi as [<- | Hi]; [exact Hy |].
          apply in_app_or in Hi. destruct Hi as [Hi | Hi]; [exact (IA2 i Hi) | exact (IBt i Hi)]. }
        assert (HlM : holds t M A1 (fld M t z 40)).
        { apply (holds_same m2 M _ (fld m2 t z 40)); [apply FM; lia | | exact H2l].
          intros i off Hi Ho. apply FM; [specialize (IA1 i Hi); lia | | exact Ho].
          left. apply (nd_ne _ x i Nall). right. apply in_or_app. right. apply in_or_app. left. exact Hi. }
        assert (HrM : holds t M (Nd y A2 B) (fld M t z 44)).
        { apply (holds_same m2 M _ (fld m2 t z 44)); [apply FM; lia | | exact H2r].
          intros i off Hi Ho. apply FM; [specialize (IYB i Hi); lia | | exact Ho].
          left. apply (nd_ne _ x i Nall). right. apply in_or_app. right. apply in_or_app. right. exact Hi. }
        assert (HLM : holds t M L (fld M t x 40)).
        { apply (holds_same m1 M _ (fld m1 t x 40)).
          - rewrite FM by lia. apply F2; lia.
          - intros i off Hi Ho. assert (Ri : 1 <= i <= N) by exact (IL i Hi).
            rewrite FM; [| lia | left; apply (nd_ne _ x i Nall); right; apply in_or_app; left; exact Hi | exact Ho].
            apply F2; [lia | | | exact Ho].
            + intros ->. apply (DLR y Hi). cbn [nodes In]. left. reflexivity.
            + intros ->. apply (DLR z Hi). cbn [nodes In]. right. apply in_or_app. left. left. reflexivity.
          - exact HL1. }
        destruct (rot_left_holds N t M HB HN ZM x z L A1 (Nd y A2 B) Hx Hz FMx HLM HlM HrM Nall IL IA1 IYB)
          as (Rz & H3 & Z3 & F3).
        exists (Nd z (Nd x L A1) (Nd y A2 B)). cbn [fst snd]. rewrite Rz.
        split; [exact H3 |]. split; [perm |]. split; [exact Z3 |].
        intros b Hb.
        rewrite (rot_bytes 44 40 M x z (x :: nodes L ++ nodes (Nd y (Nd z A1 A2) B)) b
                   ltac:(right; split; reflexivity) Rz ltac:(left; reflexivity)
                   ltac:(right; apply in_or_app; right; cbn [nodes In]; right; apply in_or_app; left; left; reflexivity) Hb).
        unfold M. rewrite stored_out
          by (intros H; apply Hb; exists x; split; [left; reflexivity | lia]).
        unfold m2.
        rewrite (rot_bytes 40 44 m1 y z (x :: nodes L ++ nodes (Nd y (Nd z A1 A2) B)) b
                   ltac:(left; split; reflexivity) Ry
                   ltac:(right; apply in_or_app; right; cbn [nodes In]; left; reflexivity)
                   ltac:(right; apply in_or_app; right; cbn [nodes In]; right; apply in_or_app; left; left; reflexivity) Hb).
        exact (B1 b Hb).
      * (* one turn *)
        assert (Nall : NoDup (x :: y :: nodes L ++ nodes A ++ nodes B)).
        { apply (Permutation_NoDup (l := x :: nodes L ++ nodes (Nd y A B))); [perm | exact Hnd0]. }
        destruct (rot_left_holds N t m1 HB HN Z1 x y L A B Hx Hy Ey HL1 HA HBt Nall IL IA IBt)
          as (Ryx & H3 & Z3 & F3).
        exists (Nd y (Nd x L A) B). cbn [fst snd]. rewrite Ryx.
        split; [exact H3 |]. split; [perm |]. split; [exact Z3 |].
        intros b Hb.
        rewrite (rot_bytes 44 40 m1 x y (x :: nodes L ++ nodes (Nd y A B)) b
                   ltac:(right; split; reflexivity) Ryx ltac:(left; reflexivity)
                   ltac:(right; apply in_or_app; right; cbn [nodes In]; left; reflexivity) Hb).
        exact (B1 b Hb).
    + (* neither: the slot itself *)
      exists (Nd x L R). cbn [fst snd].
      split; [exact H1 |]. split; [apply Permutation_refl |]. split; [exact Z1 | exact B1].
Qed.

End Bal.

Print Assumptions bal_m1_holds.
Print Assumptions bal_of_val.
Print Assumptions bal_holds.
