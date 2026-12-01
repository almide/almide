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

   The place the walk starts at is in the range whatever the operation the
   reference run gives no meaning to is: it is taken under the mask.

   NOT SAID: that a shipped table's mask is of that form, or that it holds
   an empty place (the routine that grows the table keeps it half empty;
   that routine has no theorem here). *)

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

Print Assumptions walk_comes.
Print Assumptions hput_runs_room.
Print Assumptions hget_runs_room.
