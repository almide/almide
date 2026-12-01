(* Almide trust spine — the hash table's walk comes to a place it stops at:
   the premise of GuardPartHash.v's theorems, from two facts about the table.

   GuardPartHash.v's `hput_runs`, `hput_ends`, `hget_runs` and `hget_ends`
   stand under the premise that the walk -- from the place the key starts
   at, one on under the mask each round -- comes to a place that holds the
   key or 0. Here that premise is drawn from the table itself:

     walk_comes    when the mask is all ones in its low `j` bits and nothing
                   above (2^j - 1: the room is a power of two), and SOME
                   place 0 .. 2^j - 1 holds the key or 0, the walk from any
                   place in that range comes to a place that holds the key
                   or 0 -- under such a mask the walk passes every place:
                   `n` rounds from `h` it stands at (h + n) mod 2^j.
     hput_runs_room, hget_runs_room
                   so, of such a table, the two routines have the runs
                   GuardPartHash.v describes with no premise on the walk.

     get_after_put the memory the put leaves, looked up: when moreover the
                   table's places lie in the address space and the key is
                   not 0, the walk for the same key in that memory stops at
                   the same place, that place holds the key, and its value
                   word holds the value put (as 32 bits hold it) -- which is
                   what the look-up returns (`hget_res_after_put`).

   The place the walk starts at is in the range whatever the operation the
   reference run gives no meaning to is: it is taken under the mask.

   NOT SAID: that a shipped table's mask is of that form, or that it holds
   an empty place (the routine that grows the table keeps it half empty;
   that routine has no theorem here); anything of a key that is 0 (a put of
   it and a look-up of it do not pair: the look-up answers 0 at a place
   whose key word is 0). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Znumtheory.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel GuardPartHash.
Import ListNotations.
Open Scope Z_scope.

Lemma land_mask : forall a j, 0 <= j -> Z.land a (2 ^ j - 1) = a mod 2 ^ j.
Proof.
  intros a j Hj. replace (2 ^ j - 1) with (Z.ones j) by (rewrite Z.ones_equiv, <- Z.sub_1_r; reflexivity).
  apply Z.land_ones. exact Hj.
Qed.

Lemma pow_pos : forall j, 0 <= j -> 0 < 2 ^ j.
Proof. intros j Hj. apply Z.pow_pos_nonneg; lia. Qed.

Lemma pow_divides : forall j, 0 <= j <= 32 -> (2 ^ j | M32).
Proof.
  intros j Hj. exists (2 ^ (32 - j)). rewrite <- Z.pow_add_r by lia.
  replace (32 - j + j) with 32 by lia. reflexivity.
Qed.

(* One round on, under a mask of `j` ones: one more, modulo 2^j. *)
Lemma hnext_mod : forall mask j h, 0 <= j <= 32 -> u32 mask = 2 ^ j - 1 -> 0 <= h < 2 ^ j ->
  hnext mask h = (h + 1) mod 2 ^ j.
Proof.
  intros mask j h Hj Hm Hh. unfold hnext. rewrite Hm, land_mask by lia.
  change (u32 1) with 1.
  pose proof (pow_pos j ltac:(lia)) as P0.
  assert (P : 2 ^ j <= M32).
  { unfold M32. change 4294967296 with (2 ^ 32). apply Z.pow_le_mono_r; lia. }
  assert (Uh : u32 h = h) by (unfold u32; apply Z.mod_small; lia). rewrite Uh.
  unfold u32. rewrite Z.mod_mod by (unfold M32; lia).
  symmetry. apply (Zmod_div_mod (2 ^ j) M32 (h + 1) P0 ltac:(unfold M32; lia) (pow_divides j Hj)).
Qed.

(* `n` rounds on. *)
Lemma hiter_mod : forall m t j, 0 <= j <= 32 -> u32 (hmask m t) = 2 ^ j - 1 ->
  forall n h, 0 <= h < 2 ^ j -> hiter m t n h = (h + Z.of_nat n) mod 2 ^ j.
Proof.
  intros m t j Hj Hm. pose proof (pow_pos j ltac:(lia)) as P0.
  induction n as [|n IH]; intros h Hh; cbn [hiter].
  - change (Z.of_nat 0) with 0. rewrite Z.add_0_r. symmetry. apply Z.mod_small. exact Hh.
  - rewrite (hnext_mod _ j h Hj Hm Hh). rewrite IH by (apply Z.mod_pos_bound; exact P0).
    rewrite Zplus_mod_idemp_l. f_equal. lia.
Qed.

(* The place the walk starts at is under the mask. *)
Lemma hstart_range : forall bo m t key j, 0 <= j -> u32 (hmask m t) = 2 ^ j - 1 ->
  0 <= hstart bo m t key < 2 ^ j.
Proof.
  intros bo m t key j Hj Hm. unfold hstart. rewrite Hm, land_mask by exact Hj.
  apply Z.mod_pos_bound. apply pow_pos. exact Hj.
Qed.

(* THE WALK COMES TO A PLACE IT STOPS AT, when some place holds the key or 0. *)
Theorem walk_comes : forall m t key j h q,
  0 <= j <= 32 -> u32 (hmask m t) = 2 ^ j - 1 -> 0 <= h < 2 ^ j -> 0 <= q < 2 ^ j ->
  hit m t key q = true -> exists n, hit m t key (hiter m t n h) = true.
Proof.
  intros m t key j h q Hj Hm Hh Hq Hit. pose proof (pow_pos j ltac:(lia)) as P0.
  exists (Z.to_nat ((q - h) mod 2 ^ j)).
  rewrite (hiter_mod m t j Hj Hm _ h Hh). rewrite Z2Nat.id by (apply Z.mod_pos_bound; exact P0).
  rewrite Zplus_mod_idemp_r. replace (h + (q - h)) with q by lia.
  rewrite Z.mod_small by exact Hq. exact Hit.
Qed.

(* The two routines, of a table whose mask is 2^j - 1 and that holds the key
   or an empty place somewhere: the runs of GuardPartHash.v, the premise on
   the walk discharged. *)
Theorem hput_runs_room : forall uo bo O loc m glo ev j q,
  0 <= j <= 32 -> u32 (hmask m (loc 0)) = 2 ^ j - 1 -> 0 <= q < 2 ^ j -> hit m (loc 0) (loc 1) q = true ->
  exists F tr s' d,
    run uo bo O F hput_tree (mkC loc [] m glo ev) = (tr, ORet s')
    /\ first_hit m (loc 0) (loc 1) (hstart bo m (loc 0) (loc 1)) d
    /\ hput_res m (loc 0) (loc 1) (loc 2) glo ev d (hstart bo m (loc 0) (loc 1)) s'.
Proof.
  intros uo bo O loc m glo ev j q Hj Hm Hq Hit.
  destruct (walk_comes m (loc 0) (loc 1) j _ q Hj Hm (hstart_range bo m (loc 0) (loc 1) j ltac:(lia) Hm) Hq Hit)
    as (n & Hn).
  exact (hput_runs uo bo O loc m glo ev n Hn).
Qed.

Theorem hget_runs_room : forall uo bo O g loc m glo ev j q,
  0 <= j <= 32 -> u32 (hmask m (glo g)) = 2 ^ j - 1 -> 0 <= q < 2 ^ j -> hit m (glo g) (loc 0) q = true ->
  exists F tr s', run uo bo O F (hget_tree g) (mkC loc [] m glo ev) = (tr, ORet s') /\ hget_out bo g loc m glo ev s'.
Proof.
  intros uo bo O g loc m glo ev j q Hj Hm Hq Hit.
  destruct (walk_comes m (glo g) (loc 0) j _ q Hj Hm (hstart_range bo m (glo g) (loc 0) j ltac:(lia) Hm) Hq Hit)
    as (n & Hn).
  exact (hget_runs uo bo O g loc m glo ev n (or_intror Hn)).
Qed.

(* ── a look-up after a put ── *)

Lemma u32_rng : forall x, 0 <= u32 x < M32.
Proof. intros x. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

(* The pair at a place under the mask: no 32-bit sum wraps. *)
Lemma hslot_at : forall t j h, 0 <= j <= 32 -> u32 t + 20 + 8 * 2 ^ j <= M32 -> 0 <= h < 2 ^ j ->
  u32 (hslot t h) = u32 t + 8 * h.
Proof.
  intros t j h Hj Hfit Hh. pose proof (u32_rng t) as Bt.
  unfold hslot. change (2 ^ (u32 3 mod 32)) with 8.
  assert (Uh : u32 h = h) by (unfold u32; apply Z.mod_small; lia). rewrite Uh.
  rewrite (Z.mod_small (h * 8) M32) by lia.
  assert (U8 : u32 (h * 8) = h * 8) by (unfold u32; apply Z.mod_small; lia). rewrite U8.
  unfold u32 at 1. rewrite Z.mod_mod by (unfold M32; lia). rewrite Z.mod_small by lia. lia.
Qed.

Lemma hiter_range : forall m t j, 0 <= j <= 32 -> u32 (hmask m t) = 2 ^ j - 1 ->
  forall n h, 0 <= h < 2 ^ j -> 0 <= hiter m t n h < 2 ^ j.
Proof.
  intros m t j Hj Hm n h Hh. rewrite (hiter_mod m t j Hj Hm n h Hh).
  apply Z.mod_pos_bound. apply pow_pos. lia.
Qed.

(* The walk reads the memory only for the mask. *)
Lemma hiter_mask : forall m m' t, hmask m' t = hmask m t -> forall n h, hiter m' t n h = hiter m t n h.
Proof.
  intros m m' t E. induction n as [|n IH]; intros h; cbn [hiter]; [reflexivity |]. rewrite E. apply IH.
Qed.

(* A new pair at a place: the words the three stores leave, the key word,
   the value word. `S` is the pair's address. *)
Lemma new_out : forall m t h key val x,
  x + 4 <= u32 t + 16 \/ u32 t + 20 <= x ->
  x + 4 <= u32 (hslot t h) + 20 \/ u32 (hslot t h) + 28 <= x ->
  mle (hput_new m t h key val) 4 x = mle m 4 x.
Proof.
  intros m t h key val x H1 H2. unfold hput_new. cbv zeta.
  rewrite (word_out _ (u32 t + 16) _ x) by lia.
  rewrite (word_out _ (u32 (hslot t h) + 24) _ x) by lia.
  rewrite (word_out _ (u32 (hslot t h) + 20) _ x) by lia. reflexivity.
Qed.

Lemma new_key : forall m t h key val, u32 t <= u32 (hslot t h) ->
  mle (hput_new m t h key val) 4 (u32 (hslot t h) + 20) = u32 key.
Proof.
  intros m t h key val H. unfold hput_new. cbv zeta.
  rewrite (word_out _ (u32 t + 16) _ (u32 (hslot t h) + 20)) by lia.
  rewrite (word_out _ (u32 (hslot t h) + 24) _ (u32 (hslot t h) + 20)) by lia.
  rewrite word_at. reflexivity.
Qed.

Lemma new_val : forall m t h key val, u32 t <= u32 (hslot t h) ->
  mle (hput_new m t h key val) 4 (u32 (hslot t h) + 24) = u32 val.
Proof.
  intros m t h key val H. unfold hput_new. cbv zeta.
  rewrite (word_out _ (u32 t + 16) _ (u32 (hslot t h) + 24)) by lia.
  rewrite word_at. reflexivity.
Qed.

(* THE MEMORY A PUT LEAVES, LOOKED UP: the walk for the same key stops at the
   same place; that place holds the key, and its value word the value put. *)
Theorem get_after_put : forall bo m t key val j d,
  0 <= j <= 32 -> u32 (hmask m t) = 2 ^ j - 1 -> u32 t + 20 + 8 * 2 ^ j <= M32 -> u32 key <> 0 ->
  first_hit m t key (hstart bo m t key) d ->
  let p := hiter m t d (hstart bo m t key) in
  let M' := if u32 (hkey m t p) =? u32 key then mstore m 4 (u32 (hslot t p) + 24) val else hput_new m t p key val in
  first_hit M' t key (hstart bo M' t key) d
  /\ hiter M' t d (hstart bo M' t key) = p
  /\ u32 (hkey M' t p) = u32 key
  /\ mle M' 4 (u32 (hslot t p) + 24) = u32 val.
Proof.
  intros bo m t key val j d Hj Hm Hfit Hk [Hhit Hbefore] p M'.
  pose proof (u32_rng t) as Bt. pose proof (pow_pos j ltac:(lia)) as P0.
  pose proof (hstart_range bo m t key j ltac:(lia) Hm) as Hs.
  assert (Hp : 0 <= p < 2 ^ j) by (apply (hiter_range m t j Hj Hm); exact Hs).
  pose proof (hslot_at t j p Hj Hfit Hp) as Ep.
  (* the words of the table the put leaves *)
  assert (Keep : forall a,
            (a + 4 <= u32 t + 16 \/ u32 t + 8 * p + 28 <= a \/ (u32 t + 20 <= a /\ a + 4 <= u32 t + 8 * p + 20)) ->
            mle M' 4 a = mle m 4 a).
  { intros a Ha. subst M'. destruct (u32 (hkey m t p) =? u32 key).
    - apply word_out. rewrite Ep. lia.
    - apply new_out; rewrite ?Ep; lia. }
  assert (Em : hmask M' t = hmask m t) by (unfold hmask; apply Keep; lia).
  assert (Es : hstart bo M' t key = hstart bo m t key) by (unfold hstart; rewrite Em; reflexivity).
  assert (Ei : forall n h, hiter M' t n h = hiter m t n h) by (apply hiter_mask; exact Em).
  assert (Kp : u32 (hkey M' t p) = u32 key).
  { unfold hkey. subst M'. destruct (u32 (hkey m t p) =? u32 key) eqn:E.
    - rewrite word_out by lia. apply Z.eqb_eq in E. exact E.
    - rewrite new_key by (rewrite Ep; lia). unfold u32. rewrite Z.mod_mod by (unfold M32; lia). reflexivity. }
  assert (Vp : mle M' 4 (u32 (hslot t p) + 24) = u32 val).
  { subst M'. destruct (u32 (hkey m t p) =? u32 key).
    - rewrite word_at. reflexivity.
    - apply new_val. rewrite Ep. lia. }
  split; [| split; [| split; [exact Kp | exact Vp]]].
  - rewrite Es. split.
    + rewrite Ei. fold p. unfold hit. rewrite Kp, Z.eqb_refl. reflexivity.
    + intros i Hi. rewrite Ei. pose proof (Hbefore i Hi) as Hf.
      assert (Hq : 0 <= hiter m t i (hstart bo m t key) < 2 ^ j) by (apply (hiter_range m t j Hj Hm); exact Hs).
      assert (Nq : hiter m t i (hstart bo m t key) <> p).
      { intros Eq. rewrite Eq in Hf. unfold p in Hf. rewrite Hhit in Hf. discriminate Hf. }
      assert (Eq : hkey M' t (hiter m t i (hstart bo m t key)) = hkey m t (hiter m t i (hstart bo m t key))).
      { unfold hkey. rewrite (hslot_at t j _ Hj Hfit Hq). apply Keep. lia. }
      unfold hit in Hf |- *. rewrite Eq. exact Hf.
  - rewrite Es. apply Ei.
Qed.

(* What the look-up's theorem says of that memory, then: the value put. *)
Theorem hget_res_after_put : forall bo m t key val j d glo ev s',
  0 <= j <= 32 -> u32 (hmask m t) = 2 ^ j - 1 -> u32 t + 20 + 8 * 2 ^ j <= M32 -> u32 key <> 0 ->
  first_hit m t key (hstart bo m t key) d ->
  let p := hiter m t d (hstart bo m t key) in
  let M' := if u32 (hkey m t p) =? u32 key then mstore m 4 (u32 (hslot t p) + 24) val else hput_new m t p key val in
  hget_res M' t glo ev d (hstart bo M' t key) s' -> cstk s' = [u32 val].
Proof.
  intros bo m t key val j d glo ev s' Hj Hm Hfit Hk Hd p M' H.
  destruct (get_after_put bo m t key val j d Hj Hm Hfit Hk Hd) as (_ & Ei & Kp & Vp).
  fold p in Ei, Kp, Vp. fold M' in Ei, Kp, Vp.
  unfold hget_res in H. destruct H as (H & _). rewrite Ei in H. rewrite Vp in H.
  destruct (u32 (hkey M' t p) =? 0) eqn:E; [| exact H].
  apply Z.eqb_eq in E. rewrite Kp in E. contradiction.
Qed.

Print Assumptions walk_comes.
Print Assumptions hput_runs_room.
Print Assumptions hget_runs_room.
Print Assumptions get_after_put.
Print Assumptions hget_res_after_put.
