(* Almide trust spine — the count word of a live block is at least one, and
   the allocator's steps keep that.

   GuardPartHeap.v's invariant says where the live blocks and the blocks on
   the lists lie; it reads no count word. Here the count is put beside it:

     counted L m      every live block's count word (its first word) is at
                      least one.
     counted_bump, counted_pop
                      the allocator's two paths keep it, the block they
                      answer live with count one.
     counted_keeps    a memory that agrees on the live blocks' count words
                      keeps it; so does taking a block out of the live ones.
     counted_dec      the routine that takes one from a block's count: a
                      block with count at least one is not refused (its
                      count is not zero), and when its count does not come
                      to zero the count written is still at least one.

   With these the routines that give a block up need not be told the count
   is not zero: it is so of every live block.

   NOT SAID: that the count is the number of references to the block (who
   adds one and when is of the code that copies a reference, which no
   theorem here reads). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartPutFullRuns
  GuardPartGrowRuns GuardPartDecEnd GuardPartHeap.
Import ListNotations.
Open Scope Z_scope.

Definition counted (L : blk -> Prop) (m : Z -> Z) : Prop := forall b, L b -> 1 <= word m (fst b).

Lemma u32_same : forall v, 0 <= v < M32 -> u32 v = v.
Proof. intros v H. unfold u32. apply Z.mod_small. exact H. Qed.

Lemma counted_keeps : forall (L L' : blk -> Prop) m m',
  counted L m -> (forall b, L' b -> L b) ->
  (forall b, L' b -> word m' (fst b) = word m (fst b)) -> counted L' m'.
Proof. intros L L' m m' Hc Hs He b Hb. rewrite (He b Hb). exact (Hc b (Hs b Hb)). Qed.

Lemma bump_count : forall m p n c, word (bump_mem m p n c) p = 1.
Proof.
  intros m p n c. unfold bump_mem.
  rewrite word_keep by lia. rewrite word_keep by lia. apply word_set. unfold M32. lia.
Qed.

Lemma pop_count : forall m a n c, hslot c + 4 <= a -> word (pop_mem m a n c) a = 1.
Proof.
  intros m a n c Ha. unfold pop_mem.
  rewrite word_keep by lia. rewrite word_keep by lia. apply word_set. unfold M32. lia.
Qed.

Theorem counted_bump : forall B L F m p n c,
  heap_inv B L F m p -> 0 <= c < 13 -> counted L m ->
  counted (fun x => x = (p, c) \/ L x) (bump_mem m p n c).
Proof.
  intros B L F m p n c (HB & Hp1 & Hp2 & Hin & _) Hc Hcnt b [-> | Hb].
  - cbn [fst]. rewrite bump_count. lia.
  - destruct (Hin b (or_introl Hb)) as (Cb & _ & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
    unfold bend in Eb. rewrite bump_word_out by lia. exact (Hcnt b Hb).
Qed.

Theorem counted_pop : forall B L F m p n c a rest,
  heap_inv B L F m p -> 0 <= c < 13 -> F c = a :: rest -> counted L m ->
  counted (fun x => x = (a, c) \/ L x) (pop_mem m a n c).
Proof.
  intros B L F m p n c a rest Inv Hc EF Hcnt.
  destruct (heap_pop B L F m p n c a rest Inv Hc EF) as (_ & _ & Hlive & Ha & _).
  pose proof Inv as (HB & _ & _ & Hin & _).
  pose proof (bsz_range c Hc) as Bc.
  intros b [-> | Hb].
  - cbn [fst]. rewrite pop_count by (unfold hslot; lia). lia.
  - destruct (Hin b (or_introl Hb)) as (Cb & Bb & _). pose proof (bsz_range (snd b) Cb) as Sb.
    pose proof (Hlive b Hb) as O. unfold off, bend in O. cbn [fst snd] in O.
    rewrite pop_word_out by (unfold hslot; lia). exact (Hcnt b Hb).
Qed.

Lemma kept_count : forall B L F m p m' b, heap_inv B L F m p -> L b ->
  (forall a, fst b <= a < bend b -> m' a = m a) -> word m' (fst b) = word m (fst b).
Proof.
  intros B L F m p m' b (_ & _ & _ & Hin & _) Hb Hk.
  destruct (Hin b (or_introl Hb)) as (Cb & _ & _). pose proof (bsz_range (snd b) Cb) as Sb.
  apply word_ext. intros x Hx. apply Hk. unfold bend. lia.
Qed.

(* A new block with count one, every block that was live as it was. *)
Lemma counted_new : forall B (L : blk -> Prop) F m p m' r c,
  heap_inv B L F m p -> counted L m -> word m' r = 1 ->
  (forall b a, L b -> fst b <= a < bend b -> m' a = m a) ->
  counted (fun x => x = (r, c) \/ L x) m'.
Proof.
  intros B L F m p m' r c Inv Hc H1 Hk b [-> | Hb].
  - cbn [fst]. rewrite H1. lia.
  - rewrite (kept_count B L F m p m' b Inv Hb (fun a Ha => Hk b a Hb Ha)). exact (Hc b Hb).
Qed.

(* The routine that takes one from the count. *)
Theorem counted_dec : forall m l, 1 <= word m (u32 l) ->
  dc_none m l = false
  /\ (dc_last m l = false -> 1 <= word (dec_mem m l) (u32 l)).
Proof.
  intros m l H1. pose proof (word_range m (u32 l)) as R. pose proof (eq_refl : M32 = 4294967296) as EM.
  assert (El : u32 (dc_left m l) = word m (u32 l) - 1).
  { unfold dc_left, sub32. rewrite Z.add_0_r. rewrite word_u32. change (u32 1) with 1.
    rewrite (Z.mod_small (word m (u32 l) - 1) M32) by lia. apply u32_same. lia. }
  split.
  - unfold dc_none. rewrite El. change (u32 4294967295) with 4294967295. apply Z.eqb_neq. lia.
  - intros Hl. unfold dc_last in Hl. rewrite El in Hl. apply Z.eqb_neq in Hl.
    unfold dec_mem. rewrite Z.add_0_r. rewrite word_set_u32.
    assert (E2 : u32 (sub32 (word m (u32 l)) 1) = word m (u32 l) - 1).
    { rewrite <- El. unfold dc_left. rewrite Z.add_0_r. reflexivity. }
    rewrite E2. lia.
Qed.

Print Assumptions counted_keeps.
Print Assumptions counted_bump.
Print Assumptions counted_pop.
Print Assumptions counted_dec.
Print Assumptions kept_count.
Print Assumptions counted_new.
