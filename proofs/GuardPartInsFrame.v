(* Almide trust spine — of the whole insertion into the keyed table's tree,
   and of the routine that puts an entry's key in a table: WHERE THEY WRITE,
   under a premise on the table's child words.

   GuardPartInsWhole.v's `ins_keeps` says of the slots' entry words which
   one is written and with what, with no premise -- and nothing of the child
   words, the height words or the count. Here a premise is added and those
   are spoken of.

   The table at `t` keeps its count in the word at +28 and its slots from
   +36, sixteen bytes each: slot `i` holds its entry word at 36 + 16 i, its
   two child words at 40 + 16 i and 44 + 16 i, its height word at 48 + 16 i.
   With `c` the count on entry:

     the premise   (1) slots 0 .. c + 1 lie in the address space
                       (`arr_fits (c + 1) t`: t + 36 + 16 (c + 2) <= 2^32,
                       `t` as 32 bits hold it);
                   (2) each child word of slots 0 .. c holds a number that
                       is c or less (`kids_ok c t`);
                   (3) the node the routine is called on is c or less.

     ins_frame     for every execution of the insert routine that follows
                   its calls, however deep it calls itself and whatever the
                   comparisons answer:
                   - every byte that is neither in the count word nor in
                     slots 0 .. c + 1 is as it was;
                   - the count word holds c + 1;
                   - each child word of slots 0 .. c + 1 holds a number that
                     is c + 1 or less (the premise (2), of the new count);
                   - the value it returns is c + 1 or less.

     mset_frame    the routine that puts an entry's key in a table, its call
                   of the insert routine followed. `tab_ok c t m`: the count
                   word of `t` holds c, the child words of slots 0 .. c hold
                   numbers c or less, and so does the root word (at +24).
                   Of the table `T` it goes on with, in the memory `M` it
                   calls the insert routine in (`t` and the memory it was
                   called in when there was room; else the block the
                   allocator answered, in the memory the call that gives `t`
                   up left): from `tab_ok c T M` and slots 0 .. c + 1 in the
                   address space, it ends with `tab_ok (c + 1) T`, every byte
                   that is neither in the root word, nor in the count word,
                   nor in slots 0 .. c + 1 as it was in `M`, and `T` returned.
                   So the premise is one the routine keeps: a table it is
                   called on again meets it again.
     grown_tab_ok  when the table was full (its room its count): if the
                   allocator left the bytes of the old table as they were,
                   and the call that gives the old table up left the bytes
                   of the new one, then the new table's words -- all but its
                   room -- are the old table's, word for word, and
                   `tab_ok c` of the old table in the memory the routine was
                   called in is `tab_ok c` of the new one in `M`.

   Slot 0 is among the slots that may be written: the compiler keeps it as
   the node that stands for "no child", and that a rotation never brings it
   up rests on the heights (a node that leans has a child of height one or
   more), of which nothing is assumed here.

   NOT SAID, and first: that the slots written lie in the block the table
   was asked the allocator for. A table whose ROOM word is 0 meets `tab_ok`,
   and a put in it writes slot 1, sixteen bytes past the forty asked for,
   with every theorem of this file true. GuardPartTabRoom.v puts the room in
   the premise (`tab_room`, `mset_room`) and says the writes lie in the
   block. Nor: which child word holds what after (GuardPartIns.v says one
   level of it); that the tree is balanced or ordered after, or that the new
   slot is reachable from the root; that slot 0 is left as it was; that the
   premise holds of a table the compiler's code built (it is a premise:
   `mset_frame` says the routine keeps it, not that an empty table meets
   it); that slots 0 .. c + 1 lie in the block the allocator was asked for
   (they do when the old room was one or more: the block asked for holds
   twice the room and one); that the allocator and the call that gives the
   old table up leave those bytes (premises of `grown_tab_ok`); that an
   execution of a module is an `exec_r`; that an insertion ends, or that
   there is such an execution at all. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv GuardPartFuel
  GuardPartCopyRuns GuardPartGrow GuardPartInsWhole.
Import ListNotations.
Open Scope Z_scope.

(* ── the slots, as addresses ── *)

(* Slots 0 .. N of the table at `t` lie in the address space. *)
Definition arr_fits (N t : Z) : Prop := u32 t + 36 + 16 * (N + 1) <= M32.

(* An address in slots 0 .. N. *)
Definition inarr (N t a : Z) : Prop := u32 t + 36 <= a < u32 t + 36 + 16 * (N + 1).

(* Each child word of slots 0 .. N holds a number that is N or less. *)
Definition kids_ok (N t : Z) (m : Z -> Z) : Prop :=
  forall i, 0 <= i <= N -> word m (u32 t + 16 * i + 40) <= N /\ word m (u32 t + 16 * i + 44) <= N.

Lemma arr_fits_less : forall N t, arr_fits (N + 1) t -> arr_fits N t.
Proof. intros N t H. unfold arr_fits in *. lia. Qed.

(* The slot of a number that is N or less: no 32-bit sum wraps. *)
Lemma slot_at : forall N t, arr_fits N t -> forall x, u32 x <= N -> u32 (slot t x) = u32 t + 16 * u32 x.
Proof.
  intros N t HB x Hx. rewrite u32_slot. unfold slot. change (2 ^ (u32 4 mod 32)) with 16.
  pose proof (u32_range x) as Bx. pose proof (u32_range t) as Bt. unfold arr_fits in HB.
  assert (E1 : (u32 x * 16) mod M32 = u32 x * 16) by (apply Z.mod_small; lia).
  rewrite E1.
  assert (E2 : u32 (u32 x * 16) = u32 x * 16) by (unfold u32 at 1; apply Z.mod_small; lia).
  rewrite E2. rewrite Z.mod_small by lia. lia.
Qed.

Lemma word_u32 : forall m a, u32 (word m a) = word m a.
Proof. intros m a. unfold u32. apply Z.mod_small. apply word_range. Qed.

(* Words whose four bytes are the same are the same. *)
Lemma word_ext : forall m m' a, (forall x, a <= x < a + 4 -> m x = m' x) -> word m a = word m' a.
Proof.
  intros m m' a H. unfold word. apply mle_ext. intros x Hx. apply H.
  change (Z.of_nat 4) with 4 in Hx. exact Hx.
Qed.

Lemma kid_le : forall N t m i off, arr_fits N t -> kids_ok N t m -> u32 i <= N -> off = 40 \/ off = 44 ->
  word m (u32 (slot t i) + off) <= N.
Proof.
  intros N t m i off HB K Hi Hoff. rewrite (slot_at N t HB i Hi).
  pose proof (u32_range i) as Bi.
  destruct (K (u32 i) ltac:(lia)) as [K1 K2].
  destruct Hoff as [-> | ->]; assumption.
Qed.

(* A number that is N or less stored in a child word of a slot. *)
Lemma kid_store : forall N t m i off v,
  arr_fits N t -> kids_ok N t m -> u32 i <= N -> off = 40 \/ off = 44 -> v mod M32 <= N ->
  kids_ok N t (mstore m 4 (u32 (slot t i) + off) v).
Proof.
  intros N t m i off v HB K Hi Hoff Hv j Hj. rewrite (slot_at N t HB i Hi).
  pose proof (u32_range i) as Bi. destruct (K j Hj) as [K1 K2]. split.
  - destruct (Z.eq_dec (u32 t + 16 * j + 40) (u32 t + 16 * u32 i + off)) as [E | E].
    + rewrite E, wat. exact Hv.
    + rewrite wout by lia. exact K1.
  - destruct (Z.eq_dec (u32 t + 16 * j + 44) (u32 t + 16 * u32 i + off)) as [E | E].
    + rewrite E, wat. exact Hv.
    + rewrite wout by lia. exact K2.
Qed.

(* Anything stored in the entry word or the height word of a slot. *)
Lemma oth_store : forall N t m i off v,
  arr_fits N t -> kids_ok N t m -> u32 i <= N -> off = 36 \/ off = 48 ->
  kids_ok N t (mstore m 4 (u32 (slot t i) + off) v).
Proof.
  intros N t m i off v HB K Hi Hoff j Hj. rewrite (slot_at N t HB i Hi).
  pose proof (u32_range i) as Bi. destruct (K j Hj) as [K1 K2].
  rewrite !wout by lia. split; assumption.
Qed.

(* A word of a slot stored: no byte outside the slots is written. *)
Lemma arr_store : forall N t m i off v a,
  arr_fits N t -> u32 i <= N -> off = 36 \/ off = 40 \/ off = 44 \/ off = 48 -> ~ inarr N t a ->
  mstore m 4 (u32 (slot t i) + off) v a = m a.
Proof.
  intros N t m i off v a HB Hi Hoff Ha. apply stored_out. rewrite (slot_at N t HB i Hi).
  pose proof (u32_range i) as Bi. unfold inarr in Ha. lia.
Qed.

(* ── a rotation ── *)

(* A rotation on a node that is N or less: the child words stay N or less,
   no byte outside the slots is written, and the child it brings up is N or
   less. *)
Lemma rot_ok : forall N t a b m x,
  (a = 44 /\ b = 40) \/ (a = 40 /\ b = 44) -> arr_fits N t -> kids_ok N t m -> u32 x <= N ->
  kids_ok N t (rot_mem a b m t x)
  /\ (forall z, ~ inarr N t z -> rot_mem a b m t x z = m z)
  /\ u32 (rot_y a m t x) <= N.
Proof.
  intros N t a b m x Hab HB K Hx.
  assert (Hy : u32 (rot_y a m t x) <= N).
  { unfold rot_y. rewrite word_u32. apply (kid_le N t m x a HB K Hx). lia. }
  split; [| split; [| exact Hy]].
  - unfold rot_mem, rot_m3, rot_m2, rot_m1.
    apply (oth_store N t _ _ 48 _ HB); [| exact Hy | lia].
    apply (oth_store N t _ _ 48 _ HB); [| exact Hx | lia].
    apply (kid_store N t _ _ b _ HB); [| exact Hy | lia | exact Hx].
    apply (kid_store N t _ _ a _ HB); [exact K | exact Hx | lia |].
    rewrite Z.mod_small by apply word_range.
    apply (kid_le N t m _ b HB K Hy). lia.
  - intros z Hz. unfold rot_mem, rot_m3, rot_m2, rot_m1.
    rewrite (arr_store N t _ _ 48 _ z HB Hy ltac:(lia) Hz).
    rewrite (arr_store N t _ _ 48 _ z HB Hx ltac:(lia) Hz).
    rewrite (arr_store N t _ _ b _ z HB Hy ltac:(lia) Hz).
    exact (arr_store N t _ _ a _ z HB Hx ltac:(lia) Hz).
Qed.

(* The rotation the balancing routine ends with. *)
Lemma turned_ok : forall N t a b M x mem (s' : cst),
  (a = 44 /\ b = 40) \/ (a = 40 /\ b = 44) -> arr_fits N t ->
  kids_ok N t M -> (forall z, ~ inarr N t z -> M z = mem z) -> u32 x <= N ->
  cstk s' = [rot_y a M t x] -> cmem s' = rot_mem a b M t x ->
  kids_ok N t (cmem s') /\ (forall z, ~ inarr N t z -> cmem s' z = mem z)
  /\ exists r rest, cstk s' = r :: rest /\ u32 r <= N.
Proof.
  intros N t a b M x mem s' Hab HB K Out Hx Hs Hm.
  destruct (rot_ok N t a b M x Hab HB K Hx) as (K' & O' & Hy).
  rewrite Hm. split; [exact K' |]. split.
  - intros z Hz. rewrite (O' z Hz). exact (Out z Hz).
  - exists (rot_y a M t x), []. split; [exact Hs | exact Hy].
Qed.

(* The rotation on the child first, its answer stored in the node's child
   word. *)
Lemma dbl_ok : forall N t a b m x l mem,
  (a = 44 /\ b = 40) \/ (a = 40 /\ b = 44) -> arr_fits N t ->
  kids_ok N t m -> (forall z, ~ inarr N t z -> m z = mem z) -> u32 x <= N -> u32 l <= N ->
  kids_ok N t (mstore (rot_mem a b m t l) 4 (u32 (slot t x) + b) (rot_y a m t l))
  /\ forall z, ~ inarr N t z -> mstore (rot_mem a b m t l) 4 (u32 (slot t x) + b) (rot_y a m t l) z = mem z.
Proof.
  intros N t a b m x l mem Hab HB K Out Hx Hl.
  destruct (rot_ok N t a b m l Hab HB K Hl) as (K' & O' & Hy). split.
  - apply (kid_store N t _ _ b _ HB); [exact K' | exact Hx | lia | exact Hy].
  - intros z Hz. rewrite (arr_store N t _ _ b _ z HB Hx ltac:(lia) Hz).
    rewrite (O' z Hz). exact (Out z Hz).
Qed.

(* ── the balancing routine, its rotations followed ── *)

Lemma bal_turned_ok : forall N t st loc mem glo o s',
  bal_turned st loc mem glo o s' -> loc 0 = t -> arr_fits N t -> kids_ok N t mem -> u32 (loc 1) <= N ->
  kids_ok N t (cmem s') /\ (forall z, ~ inarr N t z -> cmem s' z = mem z)
  /\ exists r rest, cstk s' = r :: rest /\ u32 r <= N.
Proof.
  intros N t st loc mem glo o s' H E0 HB K Hx. unfold bal_turned in H. cbv zeta in H. rewrite E0 in H.
  assert (K1 : kids_ok N t (bal_m1 mem t (loc 1))).
  { unfold bal_m1. apply (oth_store N t _ _ 48 _ HB); [exact K | exact Hx | lia]. }
  assert (O1 : forall z, ~ inarr N t z -> bal_m1 mem t (loc 1) z = mem z).
  { intros z Hz. unfold bal_m1. exact (arr_store N t _ _ 48 _ z HB Hx ltac:(lia) Hz). }
  destruct (heavy_l mem t (loc 1)).
  - assert (Hl : u32 (kid 40 mem t (loc 1)) <= N).
    { unfold kid. rewrite word_u32. apply (kid_le N t _ _ 40 HB K1 Hx). lia. }
    destruct H as (_ & Hs & Hm & _).
    destruct (lean_l mem t (loc 1)).
    + destruct (dbl_ok N t 44 40 (bal_m1 mem t (loc 1)) (loc 1) (kid 40 mem t (loc 1)) mem
                  (or_introl (conj eq_refl eq_refl)) HB K1 O1 Hx Hl) as (K2 & O2).
      exact (turned_ok N t 40 44 _ (loc 1) mem s' (or_intror (conj eq_refl eq_refl)) HB K2 O2 Hx Hs Hm).
    + exact (turned_ok N t 40 44 _ (loc 1) mem s' (or_intror (conj eq_refl eq_refl)) HB K1 O1 Hx Hs Hm).
  - destruct (heavy_r mem t (loc 1)).
    + assert (Hr : u32 (kid 44 mem t (loc 1)) <= N).
      { unfold kid. rewrite word_u32. apply (kid_le N t _ _ 44 HB K1 Hx). lia. }
      destruct H as (_ & Hs & Hm & _).
      destruct (lean_r mem t (loc 1)).
      * destruct (dbl_ok N t 40 44 (bal_m1 mem t (loc 1)) (loc 1) (kid 44 mem t (loc 1)) mem
                    (or_intror (conj eq_refl eq_refl)) HB K1 O1 Hx Hr) as (K2 & O2).
        exact (turned_ok N t 44 40 _ (loc 1) mem s' (or_introl (conj eq_refl eq_refl)) HB K2 O2 Hx Hs Hm).
      * exact (turned_ok N t 44 40 _ (loc 1) mem s' (or_introl (conj eq_refl eq_refl)) HB K1 O1 Hx Hs Hm).
    + destruct H as (_ & Hs & Hm & _). rewrite Hm. split; [exact K1 |]. split; [exact O1 |].
      exists (loc 1), st. split; [exact Hs | exact Hx].
Qed.

(* ── the new node ── *)

Lemma leaf_ok : forall m t e c,
  word m (u32 t + 28) = c -> arr_fits (c + 1) t -> kids_ok c t m ->
  kids_ok (c + 1) t (ins_leaf m t e)
  /\ (forall a, ~ inarr (c + 1) t a -> ~ (u32 t + 28 <= a < u32 t + 32) -> ins_leaf m t e a = m a)
  /\ word (ins_leaf m t e) (u32 t + 28) = c + 1
  /\ ins_n m t = c + 1.
Proof.
  intros m t e c Ec HB K.
  pose proof (word_range m (u32 t + 28)) as Rc. rewrite Ec in Rc.
  pose proof (u32_range t) as Bt. pose proof HB as HB'. unfold arr_fits in HB'.
  assert (Un : u32 (c + 1) = c + 1) by (unfold u32; apply Z.mod_small; lia).
  assert (En : ins_n m t = c + 1).
  { unfold ins_n. rewrite Ec. change (u32 1) with 1.
    assert (Eu : u32 c = c) by (unfold u32; apply Z.mod_small; lia).
    rewrite Eu. apply Z.mod_small. lia. }
  assert (Es : u32 (slot t (c + 1)) = u32 t + 16 * (c + 1)).
  { rewrite (slot_at (c + 1) t HB (c + 1)) by (rewrite Un; lia). rewrite Un. reflexivity. }
  unfold ins_leaf. cbv zeta. rewrite En, Es.
  split; [| split; [| split; [| reflexivity]]].
  - intros j Hj. assert (Hj' : j <= c \/ j = c + 1) by lia. destruct Hj' as [Hj' | ->].
    + destruct (K j ltac:(lia)) as [K1 K2]. rewrite !wout by lia. lia.
    + split.
      * rewrite !wout by lia. rewrite wat. rewrite Z.mod_0_l by (unfold M32; lia). lia.
      * rewrite !wout by lia. rewrite wat. rewrite Z.mod_0_l by (unfold M32; lia). lia.
  - intros a Ha Hc. unfold inarr in Ha. rewrite !stored_out by lia. reflexivity.
  - rewrite !wout by lia. rewrite wat. apply Z.mod_small. lia.
Qed.

(* ── the table: its count, its child words, its root ── *)

Definition tab_ok (c t : Z) (m : Z -> Z) : Prop :=
  word m (u32 t + 28) = c /\ kids_ok c t m /\ word m (u32 t + 24) <= c.

(* Anything stored in the root word. *)
Lemma root_store : forall N t m v, kids_ok N t m -> kids_ok N t (mstore m 4 (u32 t + 24) v).
Proof.
  intros N t m v K j Hj. destruct (K j Hj) as [K1 K2]. rewrite !wout by lia. split; assumption.
Qed.

(* Words whose four bytes are the same, each at its place, are the same. *)
Lemma word_moved : forall m m' a b, (forall j, 0 <= j < 4 -> m (a + j) = m' (b + j)) -> word m a = word m' b.
Proof.
  intros m m' a b H. unfold word. cbn [mle]. unfold mbyte.
  pose proof (H 0 ltac:(lia)) as H0. rewrite !Z.add_0_r in H0.
  pose proof (H 1 ltac:(lia)) as H1.
  pose proof (H 2 ltac:(lia)) as H2.
  replace (a + 2) with (a + 1 + 1) in H2 by lia. replace (b + 2) with (b + 1 + 1) in H2 by lia.
  pose proof (H 3 ltac:(lia)) as H3.
  replace (a + 3) with (a + 1 + 1 + 1) in H3 by lia. replace (b + 3) with (b + 1 + 1 + 1) in H3 by lia.
  rewrite H0, H1, H2, H3. reflexivity.
Qed.

(* The grown table, when the old one was full (`c` its room): byte for byte
   the old one, but for its room word, wherever the allocator left the old
   table's bytes as they were. *)
Lemma grown_bytes : forall mem A t r c,
  ms_cap mem t = c -> arr_fits c t -> arr_fits c r ->
  (forall x, u32 t + 12 <= x < u32 t + 36 + 16 * (c + 1) -> A x = mem x) ->
  forall x, u32 r + 12 <= x < u32 r + 36 + 16 * (c + 1) -> ~ (u32 r + 32 <= x < u32 r + 36) ->
  ms_grown A mem t r x = mem (u32 t + (x - u32 r)).
Proof.
  intros mem A t r c Ecap Ft Fr HA x Hx Hn.
  pose proof (u32_range t) as Bt. pose proof (u32_range r) as Br.
  pose proof (word_range mem (u32 t + 32)) as Rc. fold (ms_cap mem t) in Rc. rewrite Ecap in Rc.
  unfold arr_fits in Ft, Fr.
  assert (E1 : u32 (add32 r 12) = u32 r + 12) by (apply add32_small; lia).
  assert (E2 : u32 (add32 t 12) = u32 t + 12) by (apply add32_small; lia).
  assert (E3 : u32 (ms_copied mem t) = 24 + 16 * (c + 1)).
  { unfold ms_copied. rewrite Ecap. unfold add32, shl32.
    change (u32 1) with 1. change (u32 24) with 24. change (2 ^ (u32 4 mod 32)) with 16.
    assert (Uc : u32 c = c) by (unfold u32; apply Z.mod_small; lia). rewrite Uc.
    rewrite (Z.mod_small (c + 1) M32) by lia.
    assert (U1 : u32 (c + 1) = c + 1) by (unfold u32; apply Z.mod_small; lia). rewrite U1.
    rewrite (Z.mod_small ((c + 1) * 16) M32) by lia.
    assert (U2 : u32 ((c + 1) * 16) = (c + 1) * 16) by (unfold u32; apply Z.mod_small; lia). rewrite U2.
    rewrite (Z.mod_small (24 + (c + 1) * 16) M32) by lia.
    unfold u32. rewrite Z.mod_small by lia. lia. }
  unfold ms_grown. rewrite stored_out by lia. rewrite E1, E2, E3. unfold mcopy.
  replace ((u32 r + 12 <=? x) && (x <? u32 r + 12 + (24 + 16 * (c + 1)))) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  rewrite HA by lia. f_equal. lia.
Qed.

Theorem grown_tab_ok : forall mem A M t r c,
  tab_ok c t mem -> ms_cap mem t = c -> arr_fits c t -> arr_fits c r ->
  (forall x, u32 t + 12 <= x < u32 t + 36 + 16 * (c + 1) -> A x = mem x) ->
  (forall x, u32 r + 12 <= x < u32 r + 36 + 16 * (c + 1) -> M x = ms_grown A mem t r x) ->
  (forall off, 12 <= off -> off + 4 <= 36 + 16 * (c + 1) -> off + 4 <= 32 \/ 36 <= off ->
     word M (u32 r + off) = word mem (u32 t + off))
  /\ tab_ok c r M.
Proof.
  intros mem A M t r c HT Ecap Ft Fr HA HM.
  assert (W : forall off, 12 <= off -> off + 4 <= 36 + 16 * (c + 1) -> off + 4 <= 32 \/ 36 <= off ->
            word M (u32 r + off) = word mem (u32 t + off)).
  { intros off H1 H2 H3. apply word_moved. intros j Hj. rewrite HM by lia.
    rewrite (grown_bytes mem A t r c Ecap Ft Fr HA) by lia. f_equal. lia. }
  split; [exact W |].
  destruct HT as (Ec & K & Hr).
  pose proof (word_range mem (u32 t + 28)) as Rc. rewrite Ec in Rc.
  split; [rewrite (W 28) by lia; exact Ec |]. split; [| rewrite (W 24) by lia; exact Hr].
  intros i Hi. destruct (K i Hi) as [K1 K2].
  replace (u32 r + 16 * i + 40) with (u32 r + (16 * i + 40)) by lia.
  replace (u32 r + 16 * i + 44) with (u32 r + (16 * i + 44)) by lia.
  rewrite !W by lia.
  replace (u32 t + (16 * i + 40)) with (u32 t + 16 * i + 40) by lia.
  replace (u32 t + (16 * i + 44)) with (u32 t + 16 * i + 44) by lia.
  split; assumption.
Qed.

Print Assumptions grown_tab_ok.

Section Frame.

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
Hypothesis Hq : quiet tc = true.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.

(* A call of the balancing routine on the stack `x :: t :: _`, its rotations
   followed, in a table whose child words are N or less. *)
Lemma call_bal_ok : forall d Or y x t rest N,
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
  arr_fits N t -> kids_ok N t (cmem y) -> u32 x <= N ->
  kids_ok N t (omem Or (cev y))
  /\ (forall z, ~ inarr N t z -> omem Or (cev y) z = cmem y z)
  /\ u32 (oval Or (cev y) 0%nat) <= N.
Proof using Hb Hra Hrb Hb0 Hra0 Hrb0.
  intros d Or y x t rest N Hy [_ [H | [H | H]]] HB K Hx.
  - destruct H as (_ & O' & fuel' & s' & tr' & o' & sf & He & (Em & _ & El) & Hsf & (Bm & _ & Bv)).
    destruct d as [|d]; [destruct He |].
    pose proof (bal_turns uo bo trees tbl rhob bal ra rb d O' fuel' s' tr' o' Hb Hra Hrb Hra0 Hrb0 He sf Hsf) as T.
    pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
    rewrite Hy in L0, L1. cbn [nth Nat.sub] in L0, L1.
    change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1.
    destruct (bal_turned_ok N t _ _ _ _ _ _ T L0 HB ltac:(rewrite Em; exact K) ltac:(rewrite L1; exact Hx))
      as (K' & O'' & r & rest' & Hr & Hru).
    destruct (Bv eq_refl) as (rest'' & Bs). rewrite Bs in Hr. injection Hr as Hr _.
    rewrite Bm. split; [exact K' |]. split.
    + intros z Hz. rewrite (O'' z Hz), Em. reflexivity.
    + rewrite Hr. exact Hru.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hb in Hn. discriminate Hn.
Qed.

(* THE WHOLE INSERTION, however deep it calls itself. *)
Lemma ins_frame_at : forall d Or fuel s tr o,
  exec_r uo bo trees tbl d f Or fuel s tr o ->
  forall s', outst o s' ->
  forall t c, cloc s 0 = t -> word (cmem s) (u32 t + 28) = c ->
  arr_fits (c + 1) t -> kids_ok c t (cmem s) -> u32 (cloc s 1) <= c ->
  kids_ok (c + 1) t (cmem s')
  /\ (forall a, ~ inarr (c + 1) t a -> ~ (u32 t + 28 <= a < u32 t + 32) -> cmem s' a = cmem s a)
  /\ word (cmem s') (u32 t + 28) = c + 1
  /\ exists r rest, cstk s' = r :: rest /\ u32 r <= c + 1.
Proof using Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0.
  induction d as [|d IH]; intros Or fuel s tr1 o He s' Hs' t c Et Ec HB K Hx; [destruct He |].
  destruct (exec_r_repos uo bo trees tbl rhof (ins_tree cmp f bal) d f Or fuel s tr1 o Hf eq_refl He)
    as (tr & Hrun & Hcalls).
  pose proof (ins_ends uo bo Or cmp f bal fuel s tr o Hrun s' Hs') as P.
  unfold ins_post in P. cbv zeta in P. rewrite Et in P.
  pose proof (word_range (cmem s) (u32 t + 28)) as Rc. rewrite Ec in Rc.
  destruct (u32 (cloc s 1) =? 0).
  - destruct P as (_ & Hs & Hm & _).
    destruct (leaf_ok (cmem s) t (cloc s 5) c Ec HB K) as (L1 & L2 & L3 & L4).
    rewrite Hm. split; [exact L1 |]. split; [exact L2 |]. split; [exact L3 |].
    exists (ins_n (cmem s) t), []. split; [exact Hs |]. rewrite L4.
    unfold u32. apply Z.mod_le; [lia | unfold M32; lia].
  - destruct P as (S1 & M1 & E1 & P).
    destruct (calls_at_one3 tr 109 _ _ _ S1 M1 E1) as (y1 & I1 & Y1s & Y1m & Y1e).
    pose proof (call_quiet uo bo trees tbl d Or cmp tc y1 2%nat 1%nat Hc Hc0 Hq
                  (Hcalls 109%nat cmp 2%nat 1%nat y1 ltac:(rewrite ins_calls; cbn [In]; tauto) I1)) as Q.
    rewrite Y1e, Y1m in Q.
    assert (Side : forall fld q q', (fld = 40 \/ fld = 44) ->
              In (q, f, 7%nat, 1%nat) (calls (ins_tree cmp f bal)) ->
              ins_side Or (cstk s) fld q q' (cloc s) (cev s) tr o s' ->
              kids_ok (c + 1) t (cmem s')
              /\ (forall a, ~ inarr (c + 1) t a -> ~ (u32 t + 28 <= a < u32 t + 32) -> cmem s' a = cmem s a)
              /\ word (cmem s') (u32 t + 28) = c + 1
              /\ exists r rest, cstk s' = r :: rest /\ u32 r <= c + 1).
    { intros fld q q' Hfld Hin PS. unfold ins_side in PS. cbv zeta in PS. rewrite Et in PS.
      destruct PS as (S2 & M2 & E2 & _ & S3 & M3 & E3 & _ & Hstk & Hm & _).
      destruct (calls_at_one3 tr q _ _ _ S2 M2 E2) as (y2 & I2 & Y2s & Y2m & Y2e).
      destruct (calls_at_one3 tr 194 _ _ _ S3 M3 E3) as (y3 & I3 & Y3s & Y3m & Y3e).
      (* the call of itself: the induction hypothesis *)
      assert (R2 : kids_ok (c + 1) t (omem Or (S (cev s)))
                   /\ (forall a, ~ inarr (c + 1) t a -> ~ (u32 t + 28 <= a < u32 t + 32) ->
                         omem Or (S (cev s)) a = cmem s a)
                   /\ word (omem Or (S (cev s))) (u32 t + 28) = c + 1
                   /\ u32 (oval Or (S (cev s)) 0%nat) <= c + 1).
      { destruct (Hcalls q f 7%nat 1%nat y2 Hin I2) as [_ [H | [H | H]]].
        - destruct H as (_ & O' & fuel' & s'' & tr' & o' & sf & He' & (Em & _ & El) & Hsf & (Bm & _ & Bv)).
          pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
          rewrite Y2s in L0, L1. cbn [nth Nat.sub] in L0, L1.
          change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1.
          assert (Em' : cmem s'' = cmem s) by (rewrite Em, Y2m; exact Q).
          assert (Hx' : u32 (cloc s'' 1) <= c).
          { rewrite L1, Q, word_u32. apply (kid_le c t _ _ fld (arr_fits_less c t HB) K Hx). exact Hfld. }
          destruct (IH O' fuel' s'' tr' o' He' sf Hsf t c L0 ltac:(rewrite Em'; exact Ec) HB
                      ltac:(rewrite Em'; exact K) Hx') as (K' & O'' & C' & r & rest' & Hr & Hru).
          destruct (Bv eq_refl) as (rest'' & Bs). rewrite Bs in Hr. injection Hr as Hr _.
          rewrite <- Y2e, Bm. split; [exact K' |]. split.
          + intros a Ha Hca. rewrite (O'' a Ha Hca). rewrite Em'. reflexivity.
          + split; [exact C' |]. rewrite Hr. exact Hru.
        - destruct H as (Hneg & _). lia.
        - destruct H as (_ & Hn & _). rewrite Hf in Hn. discriminate Hn. }
      destruct R2 as (K2 & O2 & C2 & V2).
      assert (Hx1 : u32 (cloc s 1) <= c + 1) by lia.
      (* its answer stored in the node's child word *)
      assert (K3 : kids_ok (c + 1) t (cmem y3)).
      { rewrite Y3m. apply (kid_store (c + 1) t _ _ fld _ HB K2 Hx1 Hfld). exact V2. }
      assert (O3 : forall z, ~ inarr (c + 1) t z -> cmem y3 z = omem Or (S (cev s)) z).
      { intros z Hz. rewrite Y3m. apply (arr_store (c + 1) t _ _ fld _ z HB Hx1); [lia | exact Hz]. }
      (* the balancing routine *)
      destruct (call_bal_ok d Or y3 _ _ _ (c + 1) Y3s
                  (Hcalls 194%nat bal 2%nat 1%nat y3 ltac:(rewrite ins_calls; cbn [In]; tauto) I3) HB K3 Hx1)
        as (K4 & O4 & V4).
      rewrite Y3e in K4, O4, V4.
      assert (Out : forall z, ~ inarr (c + 1) t z -> cmem s' z = omem Or (S (cev s)) z).
      { intros z Hz. rewrite Hm, (O4 z Hz). exact (O3 z Hz). }
      split; [rewrite Hm; exact K4 |]. split.
      - intros a Ha Hca. rewrite (Out a Ha). exact (O2 a Ha Hca).
      - split.
        + rewrite <- C2. apply word_ext. intros z Hz. apply Out. unfold inarr. lia.
        + exists (oval Or (S (S (cev s))) 0%nat), (cstk s). split; [exact Hstk | exact V4]. }
    destruct (s32 (oval Or (cev s) 0%nat) <? s32 0).
    + exact (Side 40 147%nat 184%nat ltac:(lia) ltac:(rewrite ins_calls; cbn [In]; tauto) P).
    + exact (Side 44 184%nat 147%nat ltac:(lia) ltac:(rewrite ins_calls; cbn [In]; tauto) P).
Qed.

Theorem ins_frame : forall d Or fuel s tr o,
  exec_r uo bo trees tbl d f Or fuel s tr o ->
  forall s', outst o s' ->
  let t := cloc s 0 in
  let c := word (cmem s) (u32 t + 28) in
  arr_fits (c + 1) t -> kids_ok c t (cmem s) -> u32 (cloc s 1) <= c ->
  (forall a, ~ inarr (c + 1) t a -> ~ (u32 t + 28 <= a < u32 t + 32) -> cmem s' a = cmem s a)
  /\ word (cmem s') (u32 t + 28) = c + 1
  /\ kids_ok (c + 1) t (cmem s')
  /\ exists r rest, cstk s' = r :: rest /\ u32 r <= c + 1.
Proof using Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0.
  intros d Or fuel s tr o He s' Hs' t c HB K Hx.
  destruct (ins_frame_at d Or fuel s tr o He s' Hs' t c eq_refl eq_refl HB K Hx) as (A & B & C & D).
  split; [exact B |]. split; [exact C |]. split; [exact A | exact D].
Qed.

(* The routine that puts an entry's key in a table, its call of the insert
   routine followed: `T` the table it goes on with, `M` the memory it calls
   the insert routine in. *)
Theorem mset_frame : forall rhom fm al dc d Or fuel s tr o,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  let T := if ms_room (cmem s) (cloc s 0) then cloc s 0 else oval Or (cev s) 0%nat in
  let M := if ms_room (cmem s) (cloc s 0) then cmem s else omem Or (S (cev s)) in
  forall c, tab_ok c T M -> arr_fits (c + 1) T ->
  tab_ok (c + 1) T (cmem s')
  /\ (forall a, ~ inarr (c + 1) T a -> ~ (u32 T + 24 <= a < u32 T + 32) -> cmem s' a = M a)
  /\ cstk s' = [T].
Proof using Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0.
  intros rhom fm al dc d Or fuel s tr1 o Hm He Hs s' Hs' T M c HT HB.
  destruct (exec_r_repos uo bo trees tbl rhom (mset_tree al dc f) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & Hcalls).
  pose proof (mset_ends uo bo Or al dc f fuel s tr o Hrun Hs s' Hs') as P.
  unfold mset_post in P. cbv zeta in P.
  assert (Tail : forall k, ms_tail Or T M k (cloc s) tr o s' ->
            tab_ok (c + 1) T (cmem s')
            /\ (forall a, ~ inarr (c + 1) T a -> ~ (u32 T + 24 <= a < u32 T + 32) -> cmem s' a = M a)
            /\ cstk s' = [T]).
  { intros k PT. unfold ms_tail in PT. destruct PT as (S1 & M1 & E1 & _ & Hstk & Hmem & _).
    destruct (calls_at_one3 tr 123 _ _ _ S1 M1 E1) as (y & Iy & Ys & Ym & Ye).
    destruct HT as (Ec & K & Hroot).
    destruct (Hcalls 123%nat f 7%nat 1%nat y ltac:(cbn [calls flat_map calls1 mset_tree app In]; tauto) Iy)
      as [_ [H | [H | H]]].
    - destruct H as (_ & O' & fuel' & s'' & tr' & o' & sf & He' & (Em & _ & El) & Hsf & (Bm & _ & Bv)).
      pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
      rewrite Ys in L0, L1. cbn [nth Nat.sub] in L0, L1.
      change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1.
      assert (Em' : cmem s'' = M) by (rewrite Em; exact Ym).
      destruct (ins_frame_at d O' fuel' s'' tr' o' He' sf Hsf T c L0 ltac:(rewrite Em'; exact Ec) HB
                  ltac:(rewrite Em'; exact K) ltac:(rewrite L1, word_u32; exact Hroot))
        as (K' & O'' & C' & r & rest' & Hr & Hru).
      destruct (Bv eq_refl) as (rest'' & Bs). rewrite Bs in Hr. injection Hr as Hr _.
      rewrite Ye in Bm, Hr.
      rewrite Hmem, Bm. split; [| split; [| exact Hstk]].
      + split; [| split].
        * rewrite wout by lia. exact C'.
        * apply root_store. exact K'.
        * rewrite wat. rewrite Hr. exact Hru.
      + intros a Ha Hca. rewrite stored_out by lia. rewrite (O'' a Ha ltac:(lia)). rewrite Em'. reflexivity.
    - destruct H as (Hneg & _). lia.
    - destruct H as (_ & Hn & _). rewrite Hf in Hn. discriminate Hn. }
  subst T M. destruct (ms_room (cmem s) (cloc s 0)).
  - destruct P as (_ & _ & PT). exact (Tail _ PT).
  - destruct P as (_ & _ & _ & _ & _ & _ & PT). exact (Tail _ PT).
Qed.

End Frame.

Print Assumptions ins_frame.
Print Assumptions mset_frame.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Of a function `inss_whole` answers `true` for: in an execution of the
   module -- its trees the ones the kernel reads from its bytes -- that
   follows its calls, however deep. *)
Theorem inss_whole_frame : forall wasm cs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_whole wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel s tr o ->
    forall s', outst o s' ->
    let t := cloc s 0 in
    let c := word (cmem s) (u32 t + 28) in
    arr_fits (c + 1) t -> kids_ok c t (cmem s) -> u32 (cloc s 1) <= c ->
    (forall a, ~ inarr (c + 1) t a -> ~ (u32 t + 28 <= a < u32 t + 32) -> cmem s' a = cmem s a)
    /\ word (cmem s') (u32 t + 28) = c + 1
    /\ kids_ok (c + 1) t (cmem s')
    /\ exists r rest, cstk s' = r :: rest /\ u32 r <= c + 1.
Proof.
  intros wasm cs f cmp bal ra rb H uo bo tbl d Or fuel s tr o He s' Hs'.
  unfold inss_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[f' cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E5].
  apply andb_true_iff in E. destruct E as [E E4]. apply andb_true_iff in E. destruct E as [E E3].
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_at wasm _ f E1) as (F0 & rhof & T1). destruct (same_upto_at wasm _ bal E2) as (B0 & rhob & T2).
  destruct (tab_at wasm ra _ E3) as [Ra0 T3]. destruct (tab_at wasm rb _ E4) as [Rb0 T4].
  destruct (quiet_at wasm cmp E5) as (C0 & tc & T5 & Q).
  exact (ins_frame uo bo (tab (module_trees wasm)) tbl f cmp bal ra rb tc rhof rhob T1 T2 T3 T4 T5 Q F0 B0 Ra0 Rb0 C0
           d Or fuel s tr o He s' Hs').
Qed.

Print Assumptions inss_whole_frame.

(* The same of the routine that puts an entry's key in a table: of a function
   `msets_whole` answers `true` for. *)
Theorem msets_whole_frame : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let T := if ms_room (cmem s) (cloc s 0) then cloc s 0 else oval Or (cev s) 0%nat in
    let M := if ms_room (cmem s) (cloc s 0) then cmem s else omem Or (S (cev s)) in
    forall c, tab_ok c T M -> arr_fits (c + 1) T ->
    tab_ok (c + 1) T (cmem s')
    /\ (forall a, ~ inarr (c + 1) T a -> ~ (u32 T + 24 <= a < u32 T + 32) -> cmem s' a = M a)
    /\ cstk s' = [T].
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
  exact (mset_frame uo bo (tab (module_trees wasm)) tbl ins cmp bal ra rb tc rhof rhob T2 T3 T4 T5 T6 Q I0 B0 Ra0 Rb0 C0
           rhom f al dc d Or fuel s tr o T1 He Hs s' Hs').
Qed.

Print Assumptions msets_whole_frame.
