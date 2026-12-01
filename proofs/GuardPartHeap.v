(* Almide trust spine — the heap's own invariant: the blocks the allocator
   has given and the blocks on its lists lie apart, and the three steps of
   the allocator keep it.

   The routines' theorems (GuardPartPutFullRuns.v and after) take as
   PREMISES that the block the allocator answers lies apart from what is
   live and inside the address space. Nothing said where that comes from.
   Here the heap is given a shape, in memory alone:

     bsz c, hslot c     a size class's block (16 bytes shifted by the class)
                        and the address of the class's list head (48 + 4c).
     chain m h l        the list in memory from head `h`: each block's first
                        payload word is the next, 0 ends it.
     heap_inv B L F m p `L` the live blocks, `F c` the blocks of class `c`'s
                        list, `p` the frontier: every block of either kind
                        has a class under 13 and lies in [B, p), B at least
                        100 (above the list heads), p inside 32 bits; any
                        two of them are the same block or lie APART; no live
                        block is on a list; each class's list in memory is
                        `F c`, without repeats; each live block's capacity
                        word is its class's block less twelve.

     heap_frame         the invariant reads memory only at the list heads,
                        the first payload word of the blocks on the lists
                        and the capacity word of the live blocks.
     heap_inside        so writing inside ONE live block, off its capacity
                        word, keeps it.
     heap_bump          taking a block of class `c` at the frontier (the
                        three header words written, the frontier moved past
                        it) keeps it with the block live -- and every block
                        that was live ends at or below it.
     heap_pop           taking the head of class `c`'s list (the head set to
                        the block's next, the header written) keeps it with
                        the block live -- and the block lies apart from
                        every block that was live, at or above 100, below
                        the frontier.
     heap_free          giving a live block of class `c` back (the list's
                        head written at its first payload word, the block at
                        the head) keeps it with the block on the list and no
                        longer live.

   NOT SAID: that these three are what the allocator's and the free
   routine's trees do (GuardPartHeapAlloc.v); the large list; the growing of
   memory; anything of the count word (a live block is one the allocator
   gave and the free routine has not been given, not one that is
   referenced). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame.
Import ListNotations.
Open Scope Z_scope.

Definition bsz (c : Z) : Z := 16 * 2 ^ c.
Definition hslot (c : Z) : Z := 48 + 4 * c.

Definition blk : Type := (Z * Z)%type.
Definition bend (b : blk) : Z := fst b + bsz (snd b).
Definition off (b b' : blk) : Prop := bend b <= fst b' \/ bend b' <= fst b.

Fixpoint chain (m : Z -> Z) (h : Z) (l : list Z) : Prop :=
  match l with
  | [] => h = 0
  | a :: r => h = a /\ chain m (word m (a + 12)) r
  end.

Definition isfree (F : Z -> list Z) (b : blk) : Prop := 0 <= snd b < 13 /\ In (fst b) (F (snd b)).
Definition occ (L : blk -> Prop) (F : Z -> list Z) (b : blk) : Prop := L b \/ isfree F b.

Definition fset (F : Z -> list Z) (c : Z) (l : list Z) : Z -> list Z :=
  fun c' => if c' =? c then l else F c'.

Definition heap_inv (B : Z) (L : blk -> Prop) (F : Z -> list Z) (m : Z -> Z) (p : Z) : Prop :=
  100 <= B /\ B <= p /\ p < M32
  /\ (forall b, occ L F b -> 0 <= snd b < 13 /\ B <= fst b /\ bend b <= p)
  /\ (forall b b', occ L F b -> occ L F b' -> b = b' \/ off b b')
  /\ (forall b, L b -> ~ isfree F b)
  /\ (forall c, 0 <= c < 13 -> NoDup (F c) /\ chain m (word m (hslot c)) (F c))
  /\ (forall b, L b -> word m (fst b + 8) = bsz (snd b) - 12).

(* ── words ── *)

Lemma bsz_range : forall c, 0 <= c < 13 -> 16 <= bsz c <= 65536.
Proof.
  intros c Hc. unfold bsz.
  pose proof (Z.pow_le_mono_r 2 0 c ltac:(lia) ltac:(lia)) as H1. rewrite Z.pow_0_r in H1.
  pose proof (Z.pow_le_mono_r 2 c 12 ltac:(lia) ltac:(lia)) as H2. change (2 ^ 12) with 4096 in H2.
  lia.
Qed.

Lemma word_set : forall m a v, 0 <= v < M32 -> word (mstore m 4 a v) a = v.
Proof. intros m a v Hv. unfold word. rewrite word_at. apply Z.mod_small. exact Hv. Qed.

Lemma word_set_u32 : forall m a v, word (mstore m 4 a v) a = u32 v.
Proof. intros m a v. unfold word. rewrite word_at. reflexivity. Qed.

Lemma word_keep : forall m a v x, x + 4 <= a \/ a + 4 <= x -> word (mstore m 4 a v) x = word m x.
Proof. intros m a v x H. unfold word. apply word_out. exact H. Qed.

Lemma chain_ext : forall m m' l h,
  (forall a, In a l -> word m' (a + 12) = word m (a + 12)) -> chain m h l -> chain m' h l.
Proof.
  intros m m' l. induction l as [|a r IH]; intros h He Hc; [exact Hc |].
  destruct Hc as [Eh Hc]. split; [exact Eh |].
  rewrite (He a (or_introl eq_refl)). apply IH; [| exact Hc].
  intros e Hin. apply He. right. exact Hin.
Qed.

(* ── the invariant reads only the heap's own words ── *)

Theorem heap_frame : forall B L F m m' p,
  heap_inv B L F m p ->
  (forall c, 0 <= c < 13 -> word m' (hslot c) = word m (hslot c)) ->
  (forall b, isfree F b -> word m' (fst b + 12) = word m (fst b + 12)) ->
  (forall b, L b -> word m' (fst b + 8) = word m (fst b + 8)) ->
  heap_inv B L F m' p.
Proof.
  intros B L F m m' p (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap) Es Ef El.
  split; [exact HB |]. split; [exact Hp1 |]. split; [exact Hp2 |]. split; [exact Hin |].
  split; [exact Hoff |]. split; [exact Hlf |]. split.
  - intros c Hc. destruct (Hch c Hc) as [Nd Ch]. split; [exact Nd |].
    rewrite (Es c Hc). apply (chain_ext m m'); [| exact Ch].
    intros a Ha. assert (Fa : isfree F (a, c)) by (split; [exact Hc | exact Ha]).
    exact (Ef (a, c) Fa).
  - intros b Hb. rewrite (El b Hb). exact (Hcap b Hb).
Qed.

Theorem heap_inside : forall B L F m m' p b0,
  heap_inv B L F m p -> L b0 ->
  (forall x, ~ (fst b0 <= x < fst b0 + 8) -> ~ (fst b0 + 12 <= x < bend b0) -> m' x = m x) ->
  heap_inv B L F m' p.
Proof.
  intros B L F m m' p b0 Inv Hl0 Hout.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  destruct (Hin b0 (or_introl Hl0)) as (C0 & B0 & E0).
  pose proof (bsz_range (snd b0) C0) as S0. unfold bend in E0.
  apply (heap_frame B L F m m' p Inv).
  - intros c Hc. apply word_ext. intros x Hx. apply Hout; unfold hslot in Hx; unfold bend; lia.
  - intros b Hf. apply word_ext. intros x Hx.
    destruct (Hin b (or_intror Hf)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb. unfold bend in Eb.
    destruct (Hoff b b0 (or_intror Hf) (or_introl Hl0)) as [E | O].
    + exfalso. apply (Hlf b0 Hl0). rewrite <- E. exact Hf.
    + unfold off, bend in O. apply Hout; unfold bend; lia.
  - intros b Hl. apply word_ext. intros x Hx.
    destruct (Hin b (or_introl Hl)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb. unfold bend in Eb.
    destruct (Hoff b b0 (or_introl Hl) (or_introl Hl0)) as [E | O].
    + subst b. apply Hout; unfold bend; lia.
    + unfold off, bend in O. apply Hout; unfold bend; lia.
Qed.

(* ══ A BLOCK FROM THE FRONTIER ═════════════════════════════════════════ *)

Definition bump_mem (m : Z -> Z) (p n c : Z) : Z -> Z :=
  mstore (mstore (mstore m 4 p 1) 4 (p + 4) n) 4 (p + 8) (bsz c - 12).

Lemma bump_word_out : forall m p n c x, x + 4 <= p \/ p + 12 <= x -> word (bump_mem m p n c) x = word m x.
Proof.
  intros m p n c x H. unfold bump_mem.
  rewrite word_keep by lia. rewrite word_keep by lia. rewrite word_keep by lia. reflexivity.
Qed.

Theorem heap_bump : forall B L F m p n c,
  heap_inv B L F m p -> 0 <= c < 13 -> p + bsz c < M32 ->
  heap_inv B (fun x => x = (p, c) \/ L x) F (bump_mem m p n c) (p + bsz c)
  /\ (forall b, L b -> bend b <= p).
Proof.
  intros B L F m p n c (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap) Hc Hfit.
  pose proof (bsz_range c Hc) as Bc.
  assert (Hold : forall b, occ L F b -> bend b <= p) by (intros b Hb; apply (Hin b Hb)).
  split; [| intros b Hb; apply Hold; left; exact Hb].
  assert (Hocc : forall b, occ (fun x => x = (p, c) \/ L x) F b -> b = (p, c) \/ occ L F b).
  { intros b [[E | Hl] | Hf]; [left; exact E | right; left; exact Hl | right; right; exact Hf]. }
  split; [exact HB |]. split; [lia |]. split; [exact Hfit |].
  split.
  { intros b Hb. destruct (Hocc b Hb) as [-> | Ho].
    - unfold bend. cbn [fst snd]. lia.
    - destruct (Hin b Ho) as (A1 & A2 & A3). split; [exact A1 |]. split; [exact A2 | lia]. }
  split.
  { intros b b' Hb Hb'. destruct (Hocc b Hb) as [-> | Ho]; destruct (Hocc b' Hb') as [-> | Ho'].
    - left. reflexivity.
    - right. right. exact (Hold b' Ho').
    - right. left. exact (Hold b Ho).
    - exact (Hoff b b' Ho Ho'). }
  split.
  { intros b [-> | Hl] Hf.
    - pose proof (Hold (p, c) (or_intror Hf)) as X. unfold bend in X. cbn [fst snd] in X. lia.
    - exact (Hlf b Hl Hf). }
  split.
  { intros c' Hc'. destruct (Hch c' Hc') as [Nd Ch]. split; [exact Nd |].
    rewrite bump_word_out by (unfold hslot; lia).
    apply (chain_ext m); [| exact Ch].
    intros a Ha. apply bump_word_out. left.
    assert (Fa : isfree F (a, c')) by (split; [exact Hc' | exact Ha]).
    pose proof (Hold (a, c') (or_intror Fa)) as X. pose proof (bsz_range c' Hc') as Bc'.
    unfold bend in X. cbn [fst snd] in X. lia. }
  intros b [-> | Hl].
  - cbn [fst snd]. unfold bump_mem. apply word_set. unfold M32. lia.
  - rewrite bump_word_out; [exact (Hcap b Hl) |]. left.
    destruct (Hin b (or_introl Hl)) as (X0 & _ & X). pose proof (bsz_range (snd b) X0) as Bb.
    unfold bend in X. lia.
Qed.

(* ══ A BLOCK OFF A CLASS'S LIST ════════════════════════════════════════ *)

Definition pop_mem (m : Z -> Z) (a n c : Z) : Z -> Z :=
  mstore (mstore (mstore (mstore m 4 (hslot c) (word m (a + 12))) 4 a 1) 4 (a + 4) n) 4 (a + 8) (bsz c - 12).

Lemma pop_word_out : forall m a n c x,
  x + 4 <= hslot c \/ hslot c + 4 <= x -> x + 4 <= a \/ a + 12 <= x -> word (pop_mem m a n c) x = word m x.
Proof.
  intros m a n c x H1 H2. unfold pop_mem.
  rewrite word_keep by lia. rewrite word_keep by lia. rewrite word_keep by lia. rewrite word_keep by lia.
  reflexivity.
Qed.

Theorem heap_pop : forall B L F m p n c a rest,
  heap_inv B L F m p -> 0 <= c < 13 -> F c = a :: rest ->
  heap_inv B (fun x => x = (a, c) \/ L x) (fset F c rest) (pop_mem m a n c) p
  /\ word m (hslot c) = a
  /\ (forall b, L b -> off (a, c) b)
  /\ 100 <= a /\ a + bsz c <= p.
Proof.
  intros B L F m p n c a rest (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap) Hc EF.
  pose proof (bsz_range c Hc) as Bc.
  assert (Fa : isfree F (a, c)). { split; [exact Hc |]. cbn [fst snd]. rewrite EF. left. reflexivity. }
  destruct (Hin (a, c) (or_intror Fa)) as (_ & Ha1 & Ha2). unfold bend in Ha2. cbn [fst snd] in Ha1, Ha2.
  destruct (Hch c Hc) as [Ndc Chc]. rewrite EF in Ndc, Chc. destruct Chc as [Eh Chr].
  assert (Nar : ~ In a rest) by (inversion Ndc; assumption).
  assert (Ndr : NoDup rest) by (inversion Ndc; assumption).
  assert (Hsub : forall b, isfree (fset F c rest) b -> isfree F b).
  { intros b [Hb1 Hb2]. split; [exact Hb1 |]. unfold fset in Hb2.
    destruct (snd b =? c) eqn:E; [| exact Hb2].
    apply Z.eqb_eq in E. rewrite E, EF. right. exact Hb2. }
  assert (Hocc : forall b, occ (fun x => x = (a, c) \/ L x) (fset F c rest) b -> occ L F b).
  { intros b [[-> | Hl] | Hf]; [right; exact Fa | left; exact Hl | right; exact (Hsub b Hf)]. }
  assert (Hlive : forall b, L b -> off (a, c) b).
  { intros b Hl. destruct (Hoff (a, c) b (or_intror Fa) (or_introl Hl)) as [E | O]; [| exact O].
    exfalso. apply (Hlf b Hl). rewrite <- E. exact Fa. }
  split; [| split; [exact Eh | split; [exact Hlive | split; lia]]].
  split; [exact HB |]. split; [exact Hp1 |]. split; [exact Hp2 |].
  split; [intros b Hb; exact (Hin b (Hocc b Hb)) |].
  split; [intros b b' Hb Hb'; exact (Hoff b b' (Hocc b Hb) (Hocc b' Hb')) |].
  split.
  { intros b [-> | Hl] Hf.
    - destruct Hf as [_ Hf]. cbn [fst snd] in Hf. unfold fset in Hf. rewrite Z.eqb_refl in Hf. exact (Nar Hf).
    - exact (Hlf b Hl (Hsub b Hf)). }
  split.
  { intros c' Hc'. destruct (Z.eq_dec c' c) as [-> | Ne].
    - unfold fset. rewrite Z.eqb_refl. split; [exact Ndr |].
      assert (Es : word (pop_mem m a n c) (hslot c) = word m (a + 12)).
      { unfold pop_mem, hslot.
        rewrite word_keep by lia. rewrite word_keep by lia. rewrite word_keep by lia.
        apply word_set. apply word_range. }
      rewrite Es. apply (chain_ext m); [| exact Chr].
      intros e He.
      assert (Fe : isfree F (e, c)). { split; [exact Hc |]. cbn [fst snd]. rewrite EF. right. exact He. }
      destruct (Hin (e, c) (or_intror Fe)) as (_ & He1 & He2). unfold bend in He2. cbn [fst snd] in He1, He2.
      destruct (Hoff (e, c) (a, c) (or_intror Fe) (or_intror Fa)) as [E | O].
      + exfalso. injection E as E. subst e. exact (Nar He).
      + unfold off, bend in O. cbn [fst snd] in O. apply pop_word_out; unfold hslot; lia.
    - unfold fset. destruct (c' =? c) eqn:E; [apply Z.eqb_eq in E; contradiction |].
      destruct (Hch c' Hc') as [Nd Ch]. split; [exact Nd |].
      rewrite pop_word_out by (unfold hslot; lia).
      apply (chain_ext m); [| exact Ch].
      intros e He.
      assert (Fe : isfree F (e, c')) by (split; [exact Hc' | exact He]).
      destruct (Hin (e, c') (or_intror Fe)) as (_ & He1 & He2). unfold bend in He2. cbn [fst snd] in He1, He2.
      pose proof (bsz_range c' Hc') as Bc'.
      destruct (Hoff (e, c') (a, c) (or_intror Fe) (or_intror Fa)) as [E0 | O].
      + exfalso. injection E0 as _ E0. exact (Ne E0).
      + unfold off, bend in O. cbn [fst snd] in O. apply pop_word_out; unfold hslot; lia. }
  intros b [-> | Hl].
  - cbn [fst snd]. unfold pop_mem. apply word_set. unfold M32. lia.
  - destruct (Hin b (or_introl Hl)) as (X0 & X1 & X2). pose proof (bsz_range (snd b) X0) as Bb.
    unfold bend in X2.
    pose proof (Hlive b Hl) as O. unfold off, bend in O. cbn [fst snd] in O.
    rewrite pop_word_out; [exact (Hcap b Hl) | unfold hslot; lia | lia].
Qed.

(* ══ A BLOCK GIVEN BACK ════════════════════════════════════════════════ *)

Definition free_mem (m : Z -> Z) (b c v : Z) : Z -> Z :=
  mstore (mstore m 4 (b + 12) (word m (hslot c))) 4 (hslot c) v.

Theorem heap_free : forall B L F m p b c v,
  heap_inv B L F m p -> L (b, c) -> u32 v = b ->
  heap_inv B (fun x => L x /\ x <> (b, c)) (fset F c (b :: F c)) (free_mem m b c v) p.
Proof.
  intros B L F m p b c v (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap) Hl Hv.
  destruct (Hin (b, c) (or_introl Hl)) as (Hc & Hb1 & Hb2). unfold bend in Hb2. cbn [fst snd] in Hc, Hb1, Hb2.
  pose proof (bsz_range c Hc) as Bc.
  assert (Nf : ~ In b (F c)). { intro X. apply (Hlf (b, c) Hl). split; [exact Hc | exact X]. }
  assert (Hsub : forall x, isfree (fset F c (b :: F c)) x -> x = (b, c) \/ isfree F x).
  { intros [e c'] [Hx1 Hx2]. cbn [fst snd] in Hx1, Hx2. unfold fset in Hx2.
    destruct (c' =? c) eqn:E.
    - apply Z.eqb_eq in E. subst c'.
      destruct Hx2 as [<- | Hx2]; [left; reflexivity | right; split; [exact Hx1 | exact Hx2]].
    - right. split; [exact Hx1 | exact Hx2]. }
  assert (Hocc : forall x, occ (fun x => L x /\ x <> (b, c)) (fset F c (b :: F c)) x -> occ L F x).
  { intros x [[Hx _] | Hf]; [left; exact Hx |].
    destruct (Hsub x Hf) as [-> | Hf']; [left; exact Hl | right; exact Hf']. }
  split; [exact HB |]. split; [exact Hp1 |]. split; [exact Hp2 |].
  split; [intros x Hx; exact (Hin x (Hocc x Hx)) |].
  split; [intros x x' Hx Hx'; exact (Hoff x x' (Hocc x Hx) (Hocc x' Hx')) |].
  split.
  { intros x [Hx Ne] Hf. destruct (Hsub x Hf) as [E | Hf']; [exact (Ne E) | exact (Hlf x Hx Hf')]. }
  split.
  { intros c' Hc'. destruct (Z.eq_dec c' c) as [-> | Ne].
    - unfold fset. rewrite Z.eqb_refl. destruct (Hch c Hc) as [Nd Ch].
      split; [constructor; [exact Nf | exact Nd] |].
      cbn [chain]. split.
      + unfold free_mem. rewrite word_set_u32. exact Hv.
      + assert (E12 : word (free_mem m b c v) (b + 12) = word m (hslot c)).
        { unfold free_mem, hslot. rewrite word_keep by lia. apply word_set. apply word_range. }
        rewrite E12. apply (chain_ext m); [| exact Ch].
        intros e He.
        assert (Fe : isfree F (e, c)) by (split; [exact Hc | exact He]).
        destruct (Hin (e, c) (or_intror Fe)) as (_ & He1 & He2). unfold bend in He2. cbn [fst snd] in He1, He2.
        destruct (Hoff (e, c) (b, c) (or_intror Fe) (or_introl Hl)) as [E | O].
        * exfalso. injection E as E. subst e. exact (Nf He).
        * unfold off, bend in O. cbn [fst snd] in O. unfold free_mem, hslot.
          rewrite word_keep by lia. rewrite word_keep by lia. reflexivity.
    - unfold fset. destruct (c' =? c) eqn:E; [apply Z.eqb_eq in E; contradiction |].
      destruct (Hch c' Hc') as [Nd Ch]. split; [exact Nd |].
      assert (Es : word (free_mem m b c v) (hslot c') = word m (hslot c')).
      { unfold free_mem, hslot. rewrite word_keep by lia. rewrite word_keep by lia. reflexivity. }
      rewrite Es. apply (chain_ext m); [| exact Ch].
      intros e He.
      assert (Fe : isfree F (e, c')) by (split; [exact Hc' | exact He]).
      destruct (Hin (e, c') (or_intror Fe)) as (_ & He1 & He2). unfold bend in He2. cbn [fst snd] in He1, He2.
      pose proof (bsz_range c' Hc') as Bc'.
      destruct (Hoff (e, c') (b, c) (or_intror Fe) (or_introl Hl)) as [E0 | O].
      + exfalso. injection E0 as _ E0. exact (Ne E0).
      + unfold off, bend in O. cbn [fst snd] in O. unfold free_mem, hslot.
        rewrite word_keep by lia. rewrite word_keep by lia. reflexivity. }
  intros x [Hx Ne].
  destruct (Hin x (or_introl Hx)) as (X0 & X1 & X2). pose proof (bsz_range (snd x) X0) as Bx.
  unfold bend in X2.
  destruct (Hoff x (b, c) (or_introl Hx) (or_introl Hl)) as [E | O]; [contradiction |].
  unfold off, bend in O. cbn [fst snd] in O. unfold free_mem, hslot.
  rewrite word_keep by lia. rewrite word_keep by lia. exact (Hcap x Hx).
Qed.

Print Assumptions heap_frame.
Print Assumptions heap_inside.
Print Assumptions heap_bump.
Print Assumptions heap_pop.
Print Assumptions heap_free.
