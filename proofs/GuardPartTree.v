(* Almide trust spine — the keyed table's slots read as a TREE, and the two
   rotations on it.

   GuardPartInsRuns.v shows an insertion has an execution when the table's
   slots can be ranked (no cycle). That premise is not kept by the routine's
   own writes in every state it holds of: two slots may share a child, and
   then one insertion leaves a height stale and a later one turns the slots
   into a cycle. What IS kept is stronger, and is said here:

     tr                 a tree of slot numbers.
     hgt T, nodes T     its height; its slots, the root first.
     holds t m T x      the memory `m` holds `T` at slot `x` of the table at
                        `t`: `x` is 0 for the empty tree; else `x` is the
                        root, its two child words lead to slots that hold the
                        two subtrees, and its height word is `hgt T`.
     zero0 t m          slot 0's height word is 0 (the routines read "no
                        child" as slot 0).
     ids_in N T         every slot of `T` is one of 1 .. N.

     holds_ext          `holds` reads only the three words (two children, the
                        height) of the tree's own slots.
     height_calc        of a slot whose two children hold trees, the height
                        the routines compute (GuardPartRot.v's `height_of`)
                        is one more than the taller subtree's.
     rot_right_holds, rot_left_holds
                        the rotation (GuardPartRot.v's `rot_mem`) of a slot
                        `x` whose child `y` on that side holds a tree, the
                        slots all different: the memory it leaves holds the
                        ROTATED tree at `y`, with both heights computed anew
                        -- whatever the two height words were before -- and
                        differs from the memory before in `x`'s and `y`'s
                        words only.

   NOT SAID here (the next files): that the balancing routine and the
   insertion keep a table a tree; that the tree is ordered by its keys or
   balanced. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv GuardPartFuel
  GuardPartCmp GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame.
Import ListNotations.
Open Scope Z_scope.

Inductive tr : Type :=
| Lf
| Nd (i : Z) (l r : tr).

Fixpoint hgt (T : tr) : Z :=
  match T with
  | Lf => 0
  | Nd _ l r => Z.max (hgt l) (hgt r) + 1
  end.

Fixpoint nodes (T : tr) : list Z :=
  match T with
  | Lf => []
  | Nd i l r => i :: nodes l ++ nodes r
  end.

(* A word of slot `i`. *)
Definition fld (m : Z -> Z) (t i off : Z) : Z := word m (slot t i + off).

Fixpoint holds (t : Z) (m : Z -> Z) (T : tr) (x : Z) : Prop :=
  match T with
  | Lf => x = 0
  | Nd i l r =>
      x = i /\ holds t m l (fld m t i 40) /\ holds t m r (fld m t i 44) /\ fld m t i 48 = hgt T
  end.

Definition zero0 (t : Z) (m : Z -> Z) : Prop := fld m t 0 48 = 0.
Definition ids_in (N : Z) (T : tr) : Prop := forall i, In i (nodes T) -> 1 <= i <= N.

(* ── numbers ── *)

Lemma hgt_nonneg : forall T, 0 <= hgt T.
Proof. induction T as [|i l IHl r IHr]; cbn [hgt]; lia. Qed.

Lemma hgt_len : forall T, hgt T <= Z.of_nat (length (nodes T)).
Proof.
  induction T as [|i l IHl r IHr]; cbn [hgt nodes length]; [lia |].
  rewrite length_app. lia.
Qed.

(* Different numbers in 1 .. N: at most N of them. *)
Lemma nodup_bound : forall (l : list Z) N, NoDup l -> (forall i, In i l -> 1 <= i <= N) -> 0 <= N ->
  Z.of_nat (length l) <= N.
Proof.
  intros l N Hn Hi HN.
  assert (Hinc : incl l (map Z.of_nat (seq 1 (Z.to_nat N)))).
  { intros i Hin. specialize (Hi i Hin). apply in_map_iff. exists (Z.to_nat i).
    split; [lia |]. apply in_seq. lia. }
  pose proof (NoDup_incl_length Hn Hinc) as H. rewrite length_map, length_seq in H. lia.
Qed.

Lemma hgt_small : forall T N, NoDup (nodes T) -> ids_in N T -> 0 <= N -> hgt T <= N.
Proof. intros T N Hn Hi HN. pose proof (hgt_len T). pose proof (nodup_bound (nodes T) N Hn Hi HN). lia. Qed.

Lemma slot_lin : forall N t i, arr_fits N t -> 0 <= i <= N -> slot t i = u32 t + 16 * i.
Proof.
  intros N t i HB Hi. unfold arr_fits in HB. pose proof (u32_range t) as Bt.
  assert (Ui : u32 i = i) by (unfold u32; apply Z.mod_small; unfold M32 in *; lia).
  pose proof (slot_at N t HB i ltac:(lia)) as E. rewrite u32_slot, Ui in E. exact E.
Qed.

Lemma taller_max : forall a b, 0 <= a < M32 -> 0 <= b < M32 -> taller a b = Z.max a b.
Proof.
  intros a b Ha Hb. unfold taller.
  assert (Ua : u32 a = a) by (unfold u32; apply Z.mod_small; exact Ha).
  assert (Ub : u32 b = b) by (unfold u32; apply Z.mod_small; exact Hb).
  rewrite Ua, Ub. destruct (b <? a) eqn:E.
  - change (u32 1 =? 0) with false. cbv iota. apply Z.ltb_lt in E. lia.
  - change (u32 0 =? 0) with true. cbv iota. apply Z.ltb_ge in E. lia.
Qed.

(* ── what `holds` reads ── *)

Lemma holds_nd : forall t m i l r,
  holds t m l (fld m t i 40) -> holds t m r (fld m t i 44) -> fld m t i 48 = hgt (Nd i l r) ->
  holds t m (Nd i l r) i.
Proof. intros t m i l r Hl Hr Hh. cbn [holds]. split; [reflexivity |]. split; [exact Hl |]. split; [exact Hr | exact Hh]. Qed.

Lemma root_hgt : forall t m T x, holds t m T x -> zero0 t m -> fld m t x 48 = hgt T.
Proof.
  intros t m T x H Z0. destruct T as [|i l r]; cbn [holds] in H.
  - subst x. exact Z0.
  - destruct H as (-> & _ & _ & Hh). exact Hh.
Qed.

Lemma root_in : forall t m T x N, holds t m T x -> ids_in N T -> 0 <= N -> 0 <= x <= N.
Proof.
  intros t m T x N H Hi HN. destruct T as [|i l r]; cbn [holds] in H.
  - subst x. lia.
  - destruct H as (-> & _). specialize (Hi i ltac:(cbn [nodes In]; left; reflexivity)). lia.
Qed.

Lemma root_or : forall t m T x, holds t m T x -> x = 0 \/ In x (nodes T).
Proof.
  intros t m T x H. destruct T as [|i l r]; cbn [holds] in H.
  - left. exact H.
  - destruct H as (-> & _). right. cbn [nodes In]. left. reflexivity.
Qed.

Lemma holds_ext : forall t m m' T x,
  (forall i, In i (nodes T) ->
     fld m' t i 40 = fld m t i 40 /\ fld m' t i 44 = fld m t i 44 /\ fld m' t i 48 = fld m t i 48) ->
  holds t m T x -> holds t m' T x.
Proof.
  intros t m m' T. induction T as [|i l IHl r IHr]; intros x Hf H; cbn [holds] in *; [exact H |].
  destruct H as (-> & Hl & Hr & Hh).
  destruct (Hf i ltac:(cbn [nodes In]; left; reflexivity)) as (E40 & E44 & E48).
  split; [reflexivity |]. rewrite E40, E44, E48.
  split; [apply IHl; [intros j Hj; apply Hf; cbn [nodes In]; right; apply in_or_app; left; exact Hj | exact Hl] |].
  split; [apply IHr; [intros j Hj; apply Hf; cbn [nodes In]; right; apply in_or_app; right; exact Hj | exact Hr] |].
  exact Hh.
Qed.

(* The slot a tree's root is at is not the slot of a number the tree does
   not hold. *)
Lemma root_slot_ne : forall N t m T r k,
  arr_fits N t -> 0 <= N -> holds t m T r -> ids_in N T -> ~ In k (nodes T) -> 1 <= k <= N ->
  slot t r <> slot t k.
Proof.
  intros N t m T r k HB HN H Hi Hk Kr.
  pose proof (root_in t m T r N H Hi HN) as Rr.
  rewrite (slot_lin N t r HB Rr), (slot_lin N t k HB ltac:(lia)).
  destruct (root_or t m T r H) as [-> | Hin]; [lia |].
  intros E. apply Hk. replace k with r by lia. exact Hin.
Qed.

(* The height the routines compute. *)
Lemma height_calc : forall N t m i l r,
  arr_fits N t -> zero0 t m ->
  holds t m l (fld m t i 40) -> holds t m r (fld m t i 44) ->
  0 <= hgt l < M32 - 1 -> 0 <= hgt r < M32 - 1 ->
  height_of m t i = Z.max (hgt l) (hgt r) + 1.
Proof.
  intros N t m i l r HB Z0 Hl Hr Bl Br.
  rewrite height_of_eq.
  change (word m (slot t (word m (slot t i + 40)) + 48)) with (fld m t (fld m t i 40) 48).
  change (word m (slot t (word m (slot t i + 44)) + 48)) with (fld m t (fld m t i 44) 48).
  rewrite (root_hgt t m l _ Hl Z0), (root_hgt t m r _ Hr Z0).
  rewrite taller_max by lia. change (u32 1) with 1.
  assert (U : u32 (Z.max (hgt l) (hgt r)) = Z.max (hgt l) (hgt r)) by (unfold u32; apply Z.mod_small; lia).
  rewrite U. apply Z.mod_small. lia.
Qed.

(* ── lists with no number twice ── *)

Lemma nodup_app : forall (l1 l2 : list Z),
  NoDup (l1 ++ l2) <-> NoDup l1 /\ NoDup l2 /\ (forall a, In a l1 -> ~ In a l2).
Proof.
  induction l1 as [|a l1 IH]; intros l2; cbn [app].
  - split; [intros H; split; [constructor | split; [exact H | intros a []]] | intros (_ & H & _); exact H].
  - rewrite !NoDup_cons_iff, IH. rewrite in_app_iff. split.
    + intros (Hn & H1 & H2 & H3). split; [split; [tauto | exact H1] |]. split; [exact H2 |].
      intros c [<- | Hc]; [tauto | exact (H3 c Hc)].
    + intros ((Hn & H1) & H2 & H3). split; [| split; [exact H1 | split; [exact H2 |]]].
      * intros [H | H]; [exact (Hn H) | exact (H3 a (or_introl eq_refl) H)].
      * intros c Hc. exact (H3 c (or_intror Hc)).
Qed.

(* ══ THE TWO ROTATIONS ══════════════════════════════════════════════════ *)

(* A word of a slot that is neither of the two a rotation writes. *)
Lemma rot_fld_other : forall N t m a b x y i off,
  arr_fits N t -> rot_y a m t x = y -> 1 <= x <= N -> 1 <= y <= N -> 0 <= i <= N -> i <> x -> i <> y ->
  (a = 40 /\ b = 44) \/ (a = 44 /\ b = 40) -> off = 40 \/ off = 44 \/ off = 48 ->
  fld (rot_mem a b m t x) t i off = fld m t i off.
Proof.
  intros N t m a b x y i off HB Hy Hx Hy' Hi Nx Ny Hab Hoff. unfold fld. symmetry. apply word_ext.
  intros z Hz. symmetry. apply rot_frame; rewrite ?Hy, ?u32_slot;
    rewrite (slot_lin N t x HB ltac:(lia)) || rewrite (slot_lin N t y HB ltac:(lia));
    rewrite (slot_lin N t i HB Hi) in Hz; destruct Hab as [[-> ->] | [-> ->]]; lia.
Qed.

Section Rotate.

Variable N t : Z.
Variable m : Z -> Z.
Hypothesis HB : arr_fits N t.
Hypothesis HN : 0 <= N.
Hypothesis Z0 : zero0 t m.

Lemma small_N : N + 2 < M32.
Proof using HB. unfold arr_fits in HB. pose proof (u32_range t). unfold M32 in *. lia. Qed.

(* The left child comes up. *)
Theorem rot_right_holds : forall x y A B C,
  1 <= x <= N -> 1 <= y <= N -> fld m t x 40 = y ->
  holds t m A (fld m t y 40) -> holds t m B (fld m t y 44) -> holds t m C (fld m t x 44) ->
  NoDup (x :: y :: nodes A ++ nodes B ++ nodes C) ->
  ids_in N A -> ids_in N B -> ids_in N C ->
  let m' := rot_mem 40 44 m t x in
  rot_y 40 m t x = y
  /\ holds t m' (Nd y A (Nd x B C)) y
  /\ zero0 t m'
  /\ (forall i off, 0 <= i <= N -> i <> x -> i <> y -> off = 40 \/ off = 44 \/ off = 48 ->
        fld m' t i off = fld m t i off).
Proof using HB HN Z0.
  intros x y A B C Hx Hy Exy HA HBt HC Hnd IA IB IC m'.
  pose proof small_N as SN.
  assert (Ey : rot_y 40 m t x = y) by (unfold rot_y; rewrite u32_slot; exact Exy).
  apply NoDup_cons_iff in Hnd. destruct Hnd as [Nx Hnd]. apply NoDup_cons_iff in Hnd. destruct Hnd as [Ny Hnd].
  apply nodup_app in Hnd. destruct Hnd as (NA & Hnd & DA). apply nodup_app in Hnd. destruct Hnd as (NB & NC & DB).
  cbn [In] in Nx. rewrite !in_app_iff in Nx, Ny.
  assert (Nxy : x <> y) by (intros E; apply Nx; left; symmetry; exact E).
  assert (F : forall i off, 0 <= i <= N -> i <> x -> i <> y -> off = 40 \/ off = 44 \/ off = 48 ->
              fld m' t i off = fld m t i off).
  { intros i off Hi H1 H2 Ho.
    exact (rot_fld_other N t m 40 44 x y i off HB Ey Hx Hy Hi H1 H2 ltac:(left; split; reflexivity) Ho). }
  (* the six words of the two slots *)
  pose proof (rot_words 40 44 m t x ltac:(right; split; reflexivity)) as W. cbv zeta in W.
  change (word m (slot t x + 40)) with (fld m t x 40) in W. rewrite Exy in W.
  change (word m (slot t y + 44)) with (fld m t y 44) in W.
  change (word m (slot t x + 44)) with (fld m t x 44) in W.
  change (word m (slot t y + 40)) with (fld m t y 40) in W.
  fold m' in W.
  specialize (W ltac:(rewrite (slot_lin N t x HB ltac:(lia)), (slot_lin N t y HB ltac:(lia)); lia)
                (root_slot_ne N t m B _ x HB HN HBt IB ltac:(tauto) Hx)
                (root_slot_ne N t m B _ y HB HN HBt IB ltac:(tauto) Hy)
                (root_slot_ne N t m C _ x HB HN HC IC ltac:(tauto) Hx)
                (root_slot_ne N t m C _ y HB HN HC IC ltac:(tauto) Hy)
                (root_slot_ne N t m A _ y HB HN HA IA ltac:(tauto) Hy)).
  destruct W as (W1 & W2 & W3 & W4 & W5 & W6).
  assert (Ux : u32 x = x) by (unfold u32; apply Z.mod_small; lia).
  rewrite Ux in W1.
  (* the three subtrees are as they were *)
  assert (HA' : holds t m' A (fld m t y 40)).
  { apply (holds_ext t m m'); [| exact HA]. intros i Hi.
    assert (R : 1 <= i <= N) by exact (IA i Hi).
    repeat split; apply F; try lia; intros ->; tauto. }
  assert (HB' : holds t m' B (fld m t y 44)).
  { apply (holds_ext t m m'); [| exact HBt]. intros i Hi.
    assert (R : 1 <= i <= N) by exact (IB i Hi).
    repeat split; apply F; try lia; intros ->; tauto. }
  assert (HC' : holds t m' C (fld m t x 44)).
  { apply (holds_ext t m m'); [| exact HC]. intros i Hi.
    assert (R : 1 <= i <= N) by exact (IC i Hi).
    repeat split; apply F; try lia; intros ->; tauto. }
  assert (Z0' : zero0 t m') by (unfold zero0; rewrite F by lia; exact Z0).
  pose proof (hgt_nonneg A) as PA. pose proof (hgt_nonneg B) as PB. pose proof (hgt_nonneg C) as PC.
  pose proof (hgt_small A N NA IA HN) as SA. pose proof (hgt_small B N NB IB HN) as SB.
  pose proof (hgt_small C N NC IC HN) as SC.
  (* the node, under its old child *)
  assert (HX : holds t m' (Nd x B C) x).
  { apply holds_nd.
    - unfold fld. rewrite W2. exact HB'.
    - unfold fld. rewrite W3. exact HC'.
    - unfold fld at 1. rewrite W5.
      apply (height_calc N t m' x B C HB Z0'); [unfold fld; rewrite W2; exact HB'
        | unfold fld; rewrite W3; exact HC' | lia | lia]. }
  assert (SX : 0 <= hgt (Nd x B C) < M32 - 1) by (cbn [hgt]; lia).
  split; [exact Ey |]. split; [| split; [exact Z0' | exact F]].
  apply holds_nd.
  - unfold fld. rewrite W4. exact HA'.
  - unfold fld. rewrite W1. exact HX.
  - unfold fld at 1. rewrite W6.
    apply (height_calc N t m' y A (Nd x B C) HB Z0'); [unfold fld; rewrite W4; exact HA'
      | unfold fld; rewrite W1; exact HX | lia | exact SX].
Qed.

(* The right child comes up. *)
Theorem rot_left_holds : forall x y A B C,
  1 <= x <= N -> 1 <= y <= N -> fld m t x 44 = y ->
  holds t m A (fld m t x 40) -> holds t m B (fld m t y 40) -> holds t m C (fld m t y 44) ->
  NoDup (x :: y :: nodes A ++ nodes B ++ nodes C) ->
  ids_in N A -> ids_in N B -> ids_in N C ->
  let m' := rot_mem 44 40 m t x in
  rot_y 44 m t x = y
  /\ holds t m' (Nd y (Nd x A B) C) y
  /\ zero0 t m'
  /\ (forall i off, 0 <= i <= N -> i <> x -> i <> y -> off = 40 \/ off = 44 \/ off = 48 ->
        fld m' t i off = fld m t i off).
Proof using HB HN Z0.
  intros x y A B C Hx Hy Exy HA HBt HC Hnd IA IB IC m'.
  pose proof small_N as SN.
  assert (Ey : rot_y 44 m t x = y) by (unfold rot_y; rewrite u32_slot; exact Exy).
  apply NoDup_cons_iff in Hnd. destruct Hnd as [Nx Hnd]. apply NoDup_cons_iff in Hnd. destruct Hnd as [Ny Hnd].
  apply nodup_app in Hnd. destruct Hnd as (NA & Hnd & DA). apply nodup_app in Hnd. destruct Hnd as (NB & NC & DB).
  cbn [In] in Nx. rewrite !in_app_iff in Nx, Ny.
  assert (Nxy : x <> y) by (intros E; apply Nx; left; symmetry; exact E).
  assert (F : forall i off, 0 <= i <= N -> i <> x -> i <> y -> off = 40 \/ off = 44 \/ off = 48 ->
              fld m' t i off = fld m t i off).
  { intros i off Hi H1 H2 Ho.
    exact (rot_fld_other N t m 44 40 x y i off HB Ey Hx Hy Hi H1 H2 ltac:(right; split; reflexivity) Ho). }
  pose proof (rot_words 44 40 m t x ltac:(left; split; reflexivity)) as W. cbv zeta in W.
  change (word m (slot t x + 44)) with (fld m t x 44) in W. rewrite Exy in W.
  change (word m (slot t y + 40)) with (fld m t y 40) in W.
  change (word m (slot t x + 40)) with (fld m t x 40) in W.
  change (word m (slot t y + 44)) with (fld m t y 44) in W.
  fold m' in W.
  specialize (W ltac:(rewrite (slot_lin N t x HB ltac:(lia)), (slot_lin N t y HB ltac:(lia)); lia)
                (root_slot_ne N t m B _ x HB HN HBt IB ltac:(tauto) Hx)
                (root_slot_ne N t m B _ y HB HN HBt IB ltac:(tauto) Hy)
                (root_slot_ne N t m A _ x HB HN HA IA ltac:(tauto) Hx)
                (root_slot_ne N t m A _ y HB HN HA IA ltac:(tauto) Hy)
                (root_slot_ne N t m C _ y HB HN HC IC ltac:(tauto) Hy)).
  destruct W as (W1 & W2 & W3 & W4 & W5 & W6).
  assert (Ux : u32 x = x) by (unfold u32; apply Z.mod_small; lia).
  rewrite Ux in W1.
  assert (HA' : holds t m' A (fld m t x 40)).
  { apply (holds_ext t m m'); [| exact HA]. intros i Hi.
    assert (R : 1 <= i <= N) by exact (IA i Hi).
    repeat split; apply F; try lia; intros ->; tauto. }
  assert (HB' : holds t m' B (fld m t y 40)).
  { apply (holds_ext t m m'); [| exact HBt]. intros i Hi.
    assert (R : 1 <= i <= N) by exact (IB i Hi).
    repeat split; apply F; try lia; intros ->; tauto. }
  assert (HC' : holds t m' C (fld m t y 44)).
  { apply (holds_ext t m m'); [| exact HC]. intros i Hi.
    assert (R : 1 <= i <= N) by exact (IC i Hi).
    repeat split; apply F; try lia; intros ->; tauto. }
  assert (Z0' : zero0 t m') by (unfold zero0; rewrite F by lia; exact Z0).
  pose proof (hgt_nonneg A) as PA. pose proof (hgt_nonneg B) as PB. pose proof (hgt_nonneg C) as PC.
  pose proof (hgt_small A N NA IA HN) as SA. pose proof (hgt_small B N NB IB HN) as SB.
  pose proof (hgt_small C N NC IC HN) as SC.
  assert (HX : holds t m' (Nd x A B) x).
  { apply holds_nd.
    - unfold fld. rewrite W3. exact HA'.
    - unfold fld. rewrite W2. exact HB'.
    - unfold fld at 1. rewrite W5.
      apply (height_calc N t m' x A B HB Z0'); [unfold fld; rewrite W3; exact HA'
        | unfold fld; rewrite W2; exact HB' | lia | lia]. }
  assert (SX : 0 <= hgt (Nd x A B) < M32 - 1) by (cbn [hgt]; lia).
  split; [exact Ey |]. split; [| split; [exact Z0' | exact F]].
  apply holds_nd.
  - unfold fld. rewrite W1. exact HX.
  - unfold fld. rewrite W4. exact HC'.
  - unfold fld at 1. rewrite W6.
    apply (height_calc N t m' y (Nd x A B) C HB Z0'); [unfold fld; rewrite W1; exact HX
      | unfold fld; rewrite W4; exact HC' | exact SX | lia].
Qed.

End Rotate.

Print Assumptions holds_ext.
Print Assumptions height_calc.
Print Assumptions rot_right_holds.
Print Assumptions rot_left_holds.
