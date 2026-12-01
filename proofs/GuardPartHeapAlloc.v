(* Almide trust spine — the allocator's and the free routine's own trees do
   the three steps of GuardPartHeap.v: from a heap in the invariant, the run
   of a module's allocator from its frame is there, answers a block of a
   class that holds what was asked, apart from every live block -- and
   leaves the heap in the invariant.

   GuardPartAllocRuns.v and GuardPartAllocPop.v say what the allocator's two
   paths of a size class write (`al_mem`, `al_pop_mem`), GuardPartFreeRuns.v
   what the free routine writes (`fr_mem`): each in the allocator's own
   32-bit arithmetic, the class the count of leading zeros of the size.
   Here those are shown to be GuardPartHeap.v's `bump_mem`, `pop_mem` and
   `free_mem` of a class under 13, when `i32.clz` is the count of leading
   zeros:

     round_fits        the size asked, rounded as the allocator rounds it,
                       holds the size and the twelve bytes of the header
                       (when the rounding does not wrap), and is at least 16.
     class_facts       a rounded size that has a class: the class is under
                       13 and its block holds the size.
     al_mem_is, al_end_is, al_head_is, al_pop_mem_is, fr_mem_is
                       the allocator's words are the heap's.

     alloc_step_heap   from a heap in the invariant, the size not wrapping
                       and of a class: when the class's list is empty its
                       head reads 0, and the frontier path (the block not
                       wrapping) leaves the invariant with the block at the
                       frontier live; when the list is not empty the head is
                       its first block, and the list path leaves the
                       invariant with that block live. Either way the block
                       holds twelve bytes and the size asked, lies apart
                       from every block that was live, at or above 100, in
                       the address space.
     free_step_heap    of a live block: the free routine's path of a size
                       class leaves the invariant with the block on its
                       class's list, no longer live.

     alloc_to          the run of the allocator's tree from its frame (the
                       size its one local, the stack empty) that comes to
                       no call, with the block, the memory and the globals
                       it ends in, every byte as it was but the block's
                       header and the list heads.
     (alloc_heap_run says of the block answered, besides: its count word is
     one, its length word the length asked, its capacity word its class's
     size less twelve, and every byte of memory but its twelve header bytes
     and the list heads is as it was.)
     al_room           memory, as the run is told its size, reaches the
                       block's end -- or the growing of memory does not fail
                       and hands the run back the memory it had
                       (GuardPartAllocGrow.v).
     alloc_heap_run    of a module's function `alloc_shape` answers `true`
                       for, the frontier's global the first one its tree
                       reads (GuardPartAllocGl.v, so two uses speak of one
                       global): from a heap in the invariant there IS such a
                       run (on the frontier path under `al_room`: memory
                       enough, or grown and handed back as it was), and what
                       it ends in is `alloc_step_heap`'s.

   NOT SAID: that a growing of memory leaves memory as it was (a premise on
   the environment's answers: the reference run lets the growing leave any
   memory); the path on which the growing fails; the large list (a size
   without a class); that the oracle's answer to `memory.size` is the size
   of memory, or that memory after a growing reaches the block's end. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns GuardPartAllocGrow
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartAllocPop GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow
  GuardPartTreeInv GuardPartModExec GuardPartModBack GuardPartStrictNew GuardPartAllocGl GuardPartHeap.
Import ListNotations.
Open Scope Z_scope.

(* ── 32-bit arithmetic ── *)

Lemma u32_id : forall v, 0 <= v < M32 -> u32 v = v.
Proof. intros v H. unfold u32. apply Z.mod_small. exact H. Qed.

Lemma u32_in : forall v, 0 <= u32 v < M32.
Proof. intro v. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

Lemma land_round : forall x, 0 <= x < M32 -> Z.land x 4294967292 = x - x mod 4.
Proof.
  intros x Hx.
  assert (E0 : Z.land (Z.land x 4294967292) (Z.land x 3) = 0).
  { rewrite <- Z.land_assoc. rewrite (Z.land_comm x 3). rewrite (Z.land_assoc 4294967292 3 x).
    change (Z.land 4294967292 3) with 0. rewrite Z.land_0_l. apply Z.land_0_r. }
  assert (E1 : Z.land x 4294967292 + Z.land x 3 = x).
  { rewrite (Z.add_nocarry_lxor _ _ E0). rewrite (Z.lxor_lor _ _ E0). rewrite <- Z.land_lor_distr_r.
    change (Z.lor 4294967292 3) with (Z.ones 32). rewrite Z.land_ones by lia.
    apply Z.mod_small. change (2 ^ 32) with M32. exact Hx. }
  assert (E2 : Z.land x 3 = x mod 4).
  { change 3 with (Z.ones 2). rewrite Z.land_ones by lia. reflexivity. }
  lia.
Qed.

Lemma round_fits : forall n, al_over n = false ->
  u32 n + 12 <= u32 (al_sz n) /\ 16 <= u32 (al_sz n) /\ u32 (al_sz n) <= u32 n + 16.
Proof.
  intros n Hov.
  pose proof (u32_in n) as Rn. pose proof (eq_refl : M32 = 4294967296) as EM.
  remember (u32 (add32 n 15)) as x eqn:Dx.
  assert (Rx : 0 <= x < M32) by (rewrite Dx; apply u32_in).
  assert (Er : al_round n = x - x mod 4).
  { unfold al_round. change (u32 4294967292) with 4294967292. rewrite <- Dx. apply land_round. exact Rx. }
  pose proof (Z.mod_pos_bound x 4 ltac:(lia)) as Rm.
  pose proof (Z.mod_le x 4 ltac:(lia) ltac:(lia)) as Rl.
  assert (Ur : u32 (al_round n) = x - x mod 4) by (rewrite Er; apply u32_id; lia).
  unfold al_over in Hov. apply Z.ltb_ge in Hov. rewrite Ur in Hov.
  assert (Ex0 : x = (u32 n + 15) mod M32).
  { rewrite Dx. unfold add32. change (u32 15) with 15. apply u32_id. apply Z.mod_pos_bound. lia. }
  assert (Ex : x = u32 n + 15).
  { destruct (Z_lt_ge_dec (u32 n + 15) M32) as [Hs | Hb].
    - rewrite Ex0. apply Z.mod_small. lia.
    - exfalso.
      assert (E : (u32 n + 15) mod M32 = u32 n + 15 - M32).
      { symmetry. apply (Z.mod_unique (u32 n + 15) M32 1); [left; lia | lia]. }
      rewrite E in Ex0. lia. }
  unfold al_sz, al_tiny. rewrite Ur. change (u32 16) with 16.
  destruct (x - x mod 4 <? 16) eqn:Et.
  - apply Z.ltb_lt in Et. change (u32 16) with 16. lia.
  - apply Z.ltb_ge in Et. rewrite Ur. lia.
Qed.

(* ── the classes ── *)

Lemma cls_cases : forall c, 0 <= c < 13 ->
  c = 0 \/ c = 1 \/ c = 2 \/ c = 3 \/ c = 4 \/ c = 5 \/ c = 6 \/ c = 7 \/ c = 8 \/ c = 9 \/ c = 10 \/ c = 11
  \/ c = 12.
Proof. intros c H. lia. Qed.

Ltac cls13 c H :=
  destruct (cls_cases c H) as [E|[E|[E|[E|[E|[E|[E|[E|[E|[E|[E|[E|E]]]]]]]]]]]]; subst c.

Lemma slot_of : forall c, 0 <= c < 13 -> add32 (shl32 c 2) 48 = hslot c.
Proof. intros c H. cls13 c H; vm_compute; reflexivity. Qed.

Lemma u32_hslot : forall c, 0 <= c < 13 -> u32 (hslot c) = hslot c.
Proof. intros c H. apply u32_id. unfold hslot, M32. lia. Qed.

Lemma blk_of : forall c, 0 <= c < 13 -> shl32 16 c = bsz c.
Proof. intros c H. cls13 c H; vm_compute; reflexivity. Qed.

Lemma cap_of : forall c, 0 <= c < 13 -> sub32 (bsz c) 12 = bsz c - 12.
Proof. intros c H. cls13 c H; vm_compute; reflexivity. Qed.

Lemma cap_pop_of : forall c, 0 <= c < 13 ->
  sub32 (shl32 16 (shr32u (sub32 (hslot c) 48) 2)) 12 = bsz c - 12.
Proof. intros c H. cls13 c H; vm_compute; reflexivity. Qed.

Lemma round_of : forall c, 0 <= c < 13 -> Z.land (u32 (add32 (bsz c - 12) 15)) (u32 4294967292) = bsz c.
Proof. intros c H. cls13 c H; vm_compute; reflexivity. Qed.

Lemma bsz_small : forall c, 0 <= c < 12 -> bsz c <= 32768.
Proof.
  intros c Hc. unfold bsz.
  pose proof (Z.pow_le_mono_r 2 c 11 ltac:(lia) ltac:(lia)) as H2. change (2 ^ 11) with 2048 in H2. lia.
Qed.

Lemma cls_of_bsz : forall uo c, clz_means uo -> 0 <= c < 13 -> al_cls uo (bsz c) = c.
Proof.
  intros uo c Hclz H. unfold al_cls. cls13 c H;
    match goal with
    | |- sub32 28 (uo 103 ?v) = _ =>
        let v' := eval vm_compute in v in
        change v with v'; rewrite (Hclz v') by (unfold M32; lia); vm_compute; reflexivity
    end.
Qed.

Lemma class_facts : forall uo sz, clz_means uo -> al_classed uo sz = true -> 16 <= u32 sz ->
  exists c, 0 <= c < 13 /\ al_cls uo sz = c /\ u32 sz <= bsz c /\ bsz c <= 2 * (u32 sz - 1).
Proof.
  intros uo sz Hclz Hcl Hsz.
  pose proof (u32_in sz) as Rs. pose proof (eq_refl : M32 = 4294967296) as EM.
  assert (Ev : sub32 sz 1 = u32 sz - 1).
  { unfold sub32. change (u32 1) with 1. apply Z.mod_small. lia. }
  remember (Z.log2 (u32 sz - 1)) as k eqn:Dk.
  assert (K3 : 3 <= k).
  { pose proof (Z.log2_le_mono 15 (u32 sz - 1) ltac:(lia)) as X. change (Z.log2 15) with 3 in X.
    rewrite Dk. exact X. }
  assert (K31 : k < 32).
  { rewrite Dk. apply (proj1 (Z.log2_lt_pow2 (u32 sz - 1) 32 ltac:(lia))).
    change (2 ^ 32) with 4294967296. lia. }
  assert (Eu : uo 103 (sub32 sz 1) = 31 - k) by (rewrite Ev, Dk; apply Hclz; lia).
  assert (Ec : al_cls uo sz = k - 3).
  { unfold al_cls. rewrite Eu. unfold sub32. change (u32 28) with 28.
    rewrite (u32_id (31 - k)) by lia.
    replace (28 - (31 - k)) with (k - 3) by lia. apply Z.mod_small. lia. }
  assert (K15 : k - 3 < 13).
  { unfold al_classed in Hcl. rewrite Ec in Hcl. apply Z.ltb_lt in Hcl.
    rewrite (u32_id (k - 3)) in Hcl by lia. change (u32 13) with 13 in Hcl. exact Hcl. }
  exists (k - 3). split; [lia |]. split; [exact Ec |].
  pose proof (Z.log2_spec (u32 sz - 1) ltac:(lia)) as [Hle Hlt]. rewrite <- Dk in Hle, Hlt.
  assert (Eb : bsz (k - 3) = 2 ^ Z.succ k).
  { unfold bsz. replace (Z.succ k) with (4 + (k - 3)) by lia. rewrite Z.pow_add_r by lia. reflexivity. }
  rewrite Eb. pose proof (Z.pow_succ_r 2 k ltac:(lia)) as Ps. rewrite Ps. rewrite Ps in Hlt. lia.
Qed.

(* ── the allocator's words are the heap's ── *)

Lemma al_mem_is : forall uo m p n sz c, al_cls uo sz = c -> 0 <= c < 13 ->
  al_mem uo m p n sz = bump_mem m (u32 p) n c.
Proof.
  intros uo m p n sz c Ec Hc. unfold al_mem, bump_mem, al_blk. rewrite Ec.
  rewrite (blk_of c Hc), (cap_of c Hc), Z.add_0_r. reflexivity.
Qed.

Lemma al_end_is : forall uo p sz c, al_cls uo sz = c -> 0 <= c < 13 -> al_wrap uo p sz = false ->
  u32 (al_end uo p sz) = u32 p + bsz c /\ u32 p + bsz c < M32.
Proof.
  intros uo p sz c Ec Hc Hw.
  pose proof (bsz_range c Hc) as Bc. pose proof (u32_in p) as Rp.
  pose proof (eq_refl : M32 = 4294967296) as EM.
  assert (Ee : u32 (al_end uo p sz) = (u32 p + bsz c) mod M32).
  { unfold al_end, al_blk, add32. rewrite Ec, (blk_of c Hc). rewrite (u32_id (bsz c)) by lia.
    apply u32_id. apply Z.mod_pos_bound. lia. }
  destruct (Z_lt_ge_dec (u32 p + bsz c) M32) as [Hs | Hb].
  - split; [| exact Hs]. rewrite Ee. apply Z.mod_small. lia.
  - exfalso. unfold al_wrap in Hw. apply Z.ltb_ge in Hw. rewrite Ee in Hw.
    assert (E : (u32 p + bsz c) mod M32 = u32 p + bsz c - M32).
    { symmetry. apply (Z.mod_unique (u32 p + bsz c) M32 1); [left; lia | lia]. }
    rewrite E in Hw. lia.
Qed.

Lemma al_head_is : forall uo m sz c, al_cls uo sz = c -> 0 <= c < 13 -> al_head uo m sz = word m (hslot c).
Proof.
  intros uo m sz c Ec Hc. unfold al_head, al_slot.
  rewrite Ec, (slot_of c Hc), (u32_hslot c Hc), Z.add_0_r. reflexivity.
Qed.

Lemma al_pop_mem_is : forall uo m n sz c, al_cls uo sz = c -> 0 <= c < 13 ->
  al_pop_mem uo m n sz = pop_mem m (word m (hslot c)) n c.
Proof.
  intros uo m n sz c Ec Hc. unfold al_pop_mem. cbv zeta. rewrite (al_head_is uo m sz c Ec Hc).
  unfold al_slot. rewrite Ec, (slot_of c Hc), (u32_hslot c Hc), (cap_pop_of c Hc).
  rewrite (word_u32 m (hslot c)). rewrite !Z.add_0_r. reflexivity.
Qed.

Lemma fr_round_is : forall m l c, 0 <= c < 13 -> word m (u32 l + 8) = bsz c - 12 -> fr_round m l = bsz c.
Proof.
  intros m l c Hc E. unfold fr_round. change (mle m 4 (u32 l + 8)) with (word m (u32 l + 8)). rewrite E.
  apply round_of. exact Hc.
Qed.

Lemma fr_mem_is : forall uo m l c, clz_means uo -> 0 <= c < 13 -> word m (u32 l + 8) = bsz c - 12 ->
  fr_tiny m l = false /\ fr_mem uo m l = free_mem m (u32 l) c l.
Proof.
  intros uo m l c Hclz Hc E. pose proof (fr_round_is m l c Hc E) as Er. pose proof (bsz_range c Hc) as Bc.
  split.
  - unfold fr_tiny. rewrite Er. apply Z.ltb_ge. change (u32 16) with 16.
    rewrite u32_id by (unfold M32; lia). lia.
  - unfold fr_mem. rewrite Er. unfold al_slot.
    rewrite (cls_of_bsz uo c Hclz Hc), (slot_of c Hc), (u32_hslot c Hc), Z.add_0_r. reflexivity.
Qed.

(* ══ THE STEPS, IN THE ALLOCATOR'S OWN WORDS ════════════════════════════ *)

Theorem alloc_step_heap : forall uo B L F m (glo : Z -> Z) (gl : Z) n,
  clz_means uo -> heap_inv B L F m (u32 (glo gl)) ->
  al_over n = false -> al_classed uo (al_sz n) = true ->
  exists c, 0 <= c < 13 /\ u32 n + 12 <= bsz c /\ bsz c <= 2 * (u32 n + 15)
    /\ (F c = [] ->
          al_head uo m (al_sz n) = 0
          /\ (al_wrap uo (glo gl) (al_sz n) = false ->
                heap_inv B (fun x => x = (u32 (glo gl), c) \/ L x) F (al_mem uo m (glo gl) n (al_sz n))
                         (u32 (al_end uo (glo gl) (al_sz n)))
                /\ (forall b, L b -> off (u32 (glo gl), c) b)
                /\ 100 <= u32 (glo gl) /\ u32 (glo gl) + bsz c < M32
                /\ word (al_mem uo m (glo gl) n (al_sz n)) (u32 (glo gl)) = 1
                /\ word (al_mem uo m (glo gl) n (al_sz n)) (u32 (glo gl) + 4) = u32 n
                /\ (forall z, ~ (u32 (glo gl) <= z < u32 (glo gl) + 12) ->
                      al_mem uo m (glo gl) n (al_sz n) z = m z)))
    /\ (forall a rest, F c = a :: rest ->
          al_head uo m (al_sz n) = a /\ is0 a = false /\ u32 a = a
          /\ heap_inv B (fun x => x = (a, c) \/ L x) (fset F c rest) (al_pop_mem uo m n (al_sz n))
                      (u32 (glo gl))
          /\ (forall b, L b -> off (a, c) b) /\ 100 <= a /\ a + bsz c < M32
          /\ word (al_pop_mem uo m n (al_sz n)) a = 1
          /\ word (al_pop_mem uo m n (al_sz n)) (a + 4) = u32 n
          /\ (forall z, ~ (48 <= z < 100) -> ~ (a <= z < a + 12) -> al_pop_mem uo m n (al_sz n) z = m z)).
Proof.
  intros uo B L F m glo gl n Hclz Inv Hov Hcl.
  destruct (round_fits n Hov) as (Hn & H16 & Hup).
  destruct (class_facts uo (al_sz n) Hclz Hcl H16) as (c & Hc & Ec & Hsz & Hsu).
  exists c. split; [exact Hc |]. split; [lia |]. split; [lia |].
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  split.
  - intros EF. destruct (Hch c Hc) as [_ Ch]. rewrite EF in Ch. cbn [chain] in Ch.
    split; [rewrite (al_head_is uo m (al_sz n) c Ec Hc); exact Ch |].
    intros Hw. destruct (al_end_is uo (glo gl) (al_sz n) c Ec Hc Hw) as [Ee Hfit].
    destruct (heap_bump B L F m (u32 (glo gl)) n c Inv Hc Hfit) as [Inv' Hold].
    rewrite (al_mem_is uo m (glo gl) n (al_sz n) c Ec Hc), Ee.
    split; [exact Inv' |]. split; [intros b Hb; right; exact (Hold b Hb) |].
    split; [lia |]. split; [lia |].
    split; [unfold bump_mem; rewrite word_keep by lia; rewrite word_keep by lia; apply word_set; unfold M32; lia |].
    split; [unfold bump_mem; rewrite word_keep by lia; apply word_set_u32 |].
    intros z Hz. unfold bump_mem. rewrite !stored_out by lia. reflexivity.
  - intros a rest EF.
    destruct (heap_pop B L F m (u32 (glo gl)) n c a rest Inv Hc EF) as (Inv' & Eh & Hlive & Ha1 & Ha2).
    assert (Ua : u32 a = a) by (apply u32_id; pose proof (bsz_range c Hc); lia).
    split; [rewrite (al_head_is uo m (al_sz n) c Ec Hc); exact Eh |].
    split; [unfold is0; rewrite Ua; apply Z.eqb_neq; lia |].
    split; [exact Ua |].
    rewrite (al_pop_mem_is uo m n (al_sz n) c Ec Hc), Eh.
    split; [exact Inv' |]. split; [exact Hlive |]. split; [exact Ha1 |]. split; [lia |].
    split; [unfold pop_mem; rewrite word_keep by lia; rewrite word_keep by lia; apply word_set; unfold M32; lia |].
    split; [unfold pop_mem; rewrite word_keep by lia; apply word_set_u32 |].
    intros z H1 H2. unfold pop_mem, hslot. rewrite !stored_out by lia. reflexivity.
Qed.

Theorem free_step_heap : forall uo B L F m p l c,
  clz_means uo -> heap_inv B L F m p -> L (u32 l, c) ->
  fr_tiny m l = false
  /\ heap_inv B (fun x => L x /\ x <> (u32 l, c)) (fset F c (u32 l :: F c)) (fr_mem uo m l) p
  /\ word m (u32 l + 8) = bsz c - 12 /\ 0 <= c < 13.
Proof.
  intros uo B L F m p l c Hclz Inv Hl.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  destruct (Hin (u32 l, c) (or_introl Hl)) as (Hc & _ & _). cbn [fst snd] in Hc.
  pose proof (Hcap (u32 l, c) Hl) as E. cbn [fst snd] in E.
  destruct (fr_mem_is uo m l c Hclz Hc E) as [Et Em].
  split; [exact Et |]. split; [| split; [exact E | exact Hc]].
  rewrite Em. apply (heap_free B L F m p (u32 l) c l Inv Hl). reflexivity.
Qed.

(* ══ THE ALLOCATOR'S RUN FROM ITS FRAME ════════════════════════════════ *)

(* Memory, as the run is told its size, reaches the block's end; or the
   growing of memory does not fail and hands the run back the memory it had
   (GuardPartAllocGrow.v: the answer taken at the sixth place, five sizes of
   memory before it). *)
Definition al_room (uo : Z -> Z -> Z) (O1 : orc) (mem : Z -> Z) (p sz : Z) : Prop :=
  al_short uo (oval O1 0%nat 0%nat) p sz = false
  \/ (al_failed (oval O1 5%nat 0%nat) = false /\ omem O1 5%nat = mem).

Definition alloc_to (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (ta : list node) (O1 : orc)
  (mem glo : Z -> Z) (n r : Z) (A gA : Z -> Z) : Prop :=
  exists fuel tra oa sa rest,
    run uo bo O1 fuel ta (mkC (floc 1 [n]) [] mem glo 0%nat) = (tra, oa)
    /\ (forall q x np nr y, In (q, x, np, nr) (calls ta) -> ~ In (q, y) tra) /\ outst oa sa /\ cstk sa = r :: rest
    /\ cmem sa = A /\ cglo sa = gA
    /\ (forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> A z = mem z).

Lemma alloc_to_quiet : forall uo bo ta O1 mem glo n r A gA,
  alloc_to uo bo ta O1 mem glo n r A gA -> alloc_run_s uo bo ta O1 mem glo n r.
Proof.
  intros uo bo ta O1 mem glo n r A gA (fuel & tra & oa & sa & rest & Ra & Tm & Out & Sa & EA & _ & Fr).
  exists fuel, tra, oa, sa, rest. split; [exact Ra |]. split; [exact Tm |]. split; [exact Out |].
  split; [exact Sa |]. rewrite EA. exact Fr.
Qed.

(* The run, and besides what `alloc_heap_run` below says of it: every global
   but the frontier's is as it was. *)
Theorem alloc_heap_run_g : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo O1 B L F mem glo n, clz_means uo ->
    heap_inv B L F mem (u32 (glo gl)) -> al_over n = false -> al_classed uo (al_sz n) = true ->
    (al_head uo mem (al_sz n) = 0 ->
       al_wrap uo (glo gl) (al_sz n) = false
       /\ al_room uo O1 mem (glo gl) (al_sz n)) ->
    exists c r A gA F',
      alloc_to uo bo ta O1 mem glo n r A gA
      /\ 0 <= c < 13 /\ u32 n + 12 <= bsz c /\ bsz c <= 2 * (u32 n + 15)
      /\ heap_inv B (fun x => x = (u32 r, c) \/ L x) F' A (u32 (gA gl))
      /\ (forall b, L b -> off (u32 r, c) b) /\ 100 <= u32 r /\ u32 r + bsz c < M32
      /\ word A (u32 r) = 1
      /\ word A (u32 r + 4) = u32 n /\ word A (u32 r + 8) = bsz c - 12
      /\ (forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> A z = mem z)
      /\ (forall x, x <> gl -> gA x = glo x).
Proof.
  intros wasm al Ea.
  destruct (alloc_shape_bump_gl wasm al Ea) as (ta & gl & Fb & Ta & Hgl & Hbump).
  destruct (alloc_shape_pop wasm al Ea) as (ta' & Fp & Ta' & Hpop).
  rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_at wasm al Ea) as (_ & ta' & Ta' & Aw). rewrite Ta in Ta'. injection Ta' as <-.
  destruct (alloc_shape_grow wasm al Ea) as (ta' & gl' & Fg & Ta' & Hgl' & Hgrow).
  rewrite Ta in Ta'. injection Ta' as <-. rewrite Hgl in Hgl'. injection Hgl' as <-.
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo O1 B L F mem glo n Hclz Inv Hov Hcl Hroom.
  destruct (alloc_step_heap uo B L F mem glo gl n Hclz Inv Hov Hcl) as (c & Hc & Hn & Hup & Hemp & Hne).
  exists c.
  destruct (F c) as [| a rest] eqn:EF.
  - destruct (Hemp eq_refl) as [Eh Step]. destruct (Hroom Eh) as [Hw Hrm].
    destruct (Step Hw) as (Inv' & Hlive & H100 & Hfit & Hone & Hlen & Hfr).
    exists (glo gl), (al_mem uo mem (glo gl) n (al_sz n)), (upd_loc glo gl (al_end uo (glo gl) (al_sz n))), F.
    split.
    { destruct (al_short uo (oval O1 0%nat 0%nat) (glo gl) (al_sz n)) eqn:Hs.
      { (* memory is grown, and handed back as it was *)
        destruct Hrm as [Hf | [Hok Hkeep]]; [rewrite Hs in Hf; discriminate Hf |].
        destruct (Hgrow uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Eh Hw Hs Hok Hkeep (S Fg) ltac:(lia))
          as (tr & s' & Hrun & Nc & Sst & Sm & Sg & _).
        exists (S Fg), tr, (ONext s'), s', []. split; [exact Hrun |]. split; [exact Nc |].
        split; [reflexivity |]. split; [exact Sst |]. split; [exact Sm |]. split; [exact Sg |].
        intros z H1 H2. unfold al_mem. rewrite !stored_out by lia. reflexivity. }
      destruct (Hbump uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Eh Hw Hs (S Fb) ltac:(lia))
        as (tr & s' & Hrun & Tm & Sst & Sm & Sg & _).
      destruct (Aw uo bo O1 (S Fb) _ tr (ONext s') Hrun Tm s' eq_refl) as (r' & rest' & Sst' & Fr).
      rewrite Sst in Sst'. injection Sst' as Er _. subst r'.
      exists (S Fb), tr, (ONext s'), s', []. split; [exact Hrun |].
      split; [intros q x np nr y Hcq Hy; exact (Tm q y Hy (calls_wild ta q x np nr Hcq)) |].
      split; [reflexivity |]. split; [exact Sst |]. split; [exact Sm |]. split; [exact Sg |].
      intros z H1 H2. exact (eq_trans (f_equal (fun m => m z) (eq_sym Sm)) (Fr z H1 H2)). }
    split; [exact Hc |]. split; [exact Hn |]. split; [exact Hup |].
    split; [unfold upd_loc; rewrite Z.eqb_refl; exact Inv' |].
    split; [exact Hlive |]. split; [exact H100 |]. split; [exact Hfit |].
    split; [exact Hone |]. split; [exact Hlen |].
    split; [destruct Inv' as (_ & _ & _ & _ & _ & _ & _ & I8); exact (I8 (u32 (glo gl), c) (or_introl eq_refl)) |].
    split; [intros z _ H2; exact (Hfr z H2) |].
    intros x Hx. unfold upd_loc. destruct (gl =? x) eqn:Ex; [apply Z.eqb_eq in Ex; subst x; contradiction | reflexivity].
  - destruct (Hne a rest eq_refl) as (Eh & Hz & Ua & Inv' & Hlive & H100 & Hfit & Hone & Hlen & Hfr).
    assert (Hz' : is0 (al_head uo mem (al_sz n)) = false) by (rewrite Eh; exact Hz).
    destruct (Hpop uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Hz' (S Fp) ltac:(lia))
      as (tr & s' & Hrun & Tm & Sst & Sm & Sg & _).
    exists a, (al_pop_mem uo mem n (al_sz n)), glo, (fset F c rest).
    split.
    { destruct (Aw uo bo O1 (S Fp) _ tr (ORet s') Hrun Tm s' eq_refl) as (r' & rest' & Sst' & Fr).
      rewrite Sst in Sst'. injection Sst' as Er _. subst r'.
      exists (S Fp), tr, (ORet s'), s', []. split; [exact Hrun |].
      split; [intros q x np nr y Hcq Hy; exact (Tm q y Hy (calls_wild ta q x np nr Hcq)) |].
      split; [reflexivity |]. split; [exact (eq_trans Sst (f_equal (fun h => [h]) Eh)) |].
      split; [exact Sm |]. split; [exact Sg |].
      intros z H1 H2. rewrite <- Eh in H2. exact (eq_trans (f_equal (fun m => m z) (eq_sym Sm)) (Fr z H1 H2)). }
    split; [exact Hc |]. split; [exact Hn |]. split; [exact Hup |].
    rewrite Ua. split; [exact Inv' |]. split; [exact Hlive |]. split; [exact H100 |]. split; [exact Hfit |].
    split; [exact Hone |]. split; [exact Hlen |].
    split; [destruct Inv' as (_ & _ & _ & _ & _ & _ & _ & I8); exact (I8 (a, c) (or_introl eq_refl)) |].
    split; [exact Hfr | intros x _; reflexivity].
Qed.

Theorem alloc_heap_run : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo O1 B L F mem glo n, clz_means uo ->
    heap_inv B L F mem (u32 (glo gl)) -> al_over n = false -> al_classed uo (al_sz n) = true ->
    (al_head uo mem (al_sz n) = 0 ->
       al_wrap uo (glo gl) (al_sz n) = false
       /\ al_room uo O1 mem (glo gl) (al_sz n)) ->
    exists c r A gA F',
      alloc_to uo bo ta O1 mem glo n r A gA
      /\ 0 <= c < 13 /\ u32 n + 12 <= bsz c /\ bsz c <= 2 * (u32 n + 15)
      /\ heap_inv B (fun x => x = (u32 r, c) \/ L x) F' A (u32 (gA gl))
      /\ (forall b, L b -> off (u32 r, c) b) /\ 100 <= u32 r /\ u32 r + bsz c < M32
      /\ word A (u32 r) = 1
      /\ word A (u32 r + 4) = u32 n /\ word A (u32 r + 8) = bsz c - 12
      /\ (forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> A z = mem z).
Proof.
  intros wasm al Ea. destruct (alloc_heap_run_g wasm al Ea) as (ta & gl & Ta & Hgl & H).
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo O1 B L F mem glo n Hclz Inv Hov Hcl Hroom.
  destruct (H uo bo O1 B L F mem glo n Hclz Inv Hov Hcl Hroom)
    as (c & r & A & gA & F' & H1 & H2 & H3 & H4 & H5 & H6 & H7 & H8 & H9 & H10 & H11 & H12 & _).
  exists c, r, A, gA, F'.
  exact (conj H1 (conj H2 (conj H3 (conj H4 (conj H5 (conj H6 (conj H7 (conj H8 (conj H9 (conj H10 (conj H11 H12))))))))))).
Qed.

Print Assumptions round_fits.
Print Assumptions class_facts.
Print Assumptions alloc_step_heap.
Print Assumptions free_step_heap.
Print Assumptions alloc_heap_run_g.
Print Assumptions alloc_heap_run.
