(* Almide v1 trust spine — #576 second slice: the STRUCTURAL leg's `$alloc`
   tree realizes the modeled take/bump discipline.

   StructuralRuntime.v (the first slice) proved `$inc`/`$dec_flat`/`$free`
   realize the modeled RC transitions and the class filing, and proved the
   class-math keystones. This file transcribes `emit_alloc`'s tree
   (crates/almide-wasm/src/runtime_alloc.rs) and proves its two ALLOCATION
   paths:

     `alloc_pops_filed_head` — when the computed class's list holds a
        head, `$alloc` returns exactly that head, UNLINKS it (the slot
        receives the head's next pointer — the inverse of `$free`'s push),
        and writes the header rc=1 / len / cap = 16*2^class - PAYLOAD.
        This is `FreeList.alloc`'s free-list branch made concrete, and
        the produced cap is precisely the hypothesis
        `dec_unique_files_take_class` consumes — the reuse CYCLE closes:
        take at class c → release → refile at class c → next take pops it.

     `alloc_class_hit` / `alloc_class_bump` (#5062) — when the class list
        is empty, `$alloc` runs the large-list take for the class-rounded
        want: a hit is returned as is; otherwise the bump proceeds from the
        (possibly lowered) frontier by the class-rounded want, with the
        same header shape.

     `alloc_large_hit` / `alloc_large_bump` (#3348) — above the class
        table (totals over 64 KiB) `$alloc` first runs the large-list take
        (LargeTree.v): a hit is returned as is; otherwise the bump proceeds
        from the (possibly lowered) frontier by the EXACT want.

   HONEST SCOPE, stated plainly:
   - Same tree-level binding as slice 1: the transcription is pinned to
     the emitted bytes by the Rust-side hash pin
     (`runtime_alloc.rs::runtime_trees_match_the_proof_transcription` —
     extended to `$alloc` modulo its one per-program immediate, the OOM
     message address, which the pin masks).
   - The GROW arm: the `memory.grow` guard is transcribed exactly, and
     both allocation theorems carry the no-grow hypothesis
     (`next <= pages * 64Ki`) — the geometric-growth policy is
     deliberately behavior-free (memory.size is not observable from the
     language) and the OOM exit is the fixture-gated C-197 contract, so
     the grow BODY is modeled as one abstract step (`SGrow`) whose
     instruction-level transcription joins the byte-binding half. Under
     the no-grow hypothesis it is unreached, which `alloc_class_bump`
     states.
   - The WRAP guard (#1908): `next <u base` after the bump computation is
     the i32 frontier having wrapped past 4 GiB; the tree dies in the
     C-197 form there. Its body is the abstract `SOom` (an abort outcome,
     `AAbort`), transcribed instruction-for-instruction by the
     byte-binding half. Over Z the frontier never wraps, so on the proven
     paths the guard is a skipped `if` — `alloc_class_bump` also states
     the outcome is a return, never the abort.
   - The LENGTH-WRAP guard (#4396): `want <u len` right after the want
     computation is `len + 15` having wrapped past 2^32 (a request within
     15 of it); the tree dies in the C-197 form there, before any block
     exists. Its body is the same abstract `SOom`. Over Z the want covers
     the length (`want_covers_len`), so on the proven paths it is a
     skipped `if`.
   - i32 vs Z as in slice 1: nonnegative, well below 2^31, bounds carried
     explicitly. *)

From AlmideTrust Require Import RuntimeModel.
From AlmideTrust Require Import StructuralRuntime.
From AlmideTrust Require LargeTree.
From Stdlib Require Import ZArith.
From Stdlib Require Import List.
Import ListNotations.
From Stdlib Require Import Lia.
Open Scope Z_scope.

(* The want covers the length it rounds: `(l + 15) & -4 >= l + 12`, so the
   length-wrap guard `want <u len` (#4396) is false on every proven path. A
   want of at least 16 forces `l + 15 >= 0` (a negative AND is negative). *)
Lemma want_covers_len : forall l w,
  w = Z.land (l + 15) (-4) -> 16 <= w -> (w <? l) = false.
Proof.
  intros l w Hw H16.
  apply Z.ltb_ge.
  assert (Hx : 0 <= l + 15).
  { destruct (Z.le_gt_cases 0 (l + 15)) as [h | h]; [exact h |].
    exfalso.
    assert (Hn : 0 <= Z.land (l + 15) (-4)) by lia.
    apply Z.land_nonneg in Hn. lia. }
  replace (-4) with (Z.lnot 3) in Hw by reflexivity.
  assert (Hsub : Z.land (l + 15) (Z.lnot 3) = (l + 15) - Z.land (l + 15) 3).
  { symmetry. apply Z.sub_land_same_l. }
  assert (Hmod : Z.land (l + 15) (Z.ones 2) = (l + 15) mod 2 ^ 2).
  { apply Z.land_ones. lia. }
  change (Z.ones 2) with 3 in Hmod.
  change (2 ^ 2) with 4 in Hmod.
  pose proof (Z.mod_pos_bound (l + 15) 4 ltac:(lia)) as Hb.
  rewrite Hsub, Hmod in Hw.
  lia.
Qed.

(* The large-list loops stay folded under the trees' reductions. *)
Arguments LargeTree.ltake_run_of : simpl never.
Arguments LargeTree.ltake_run : simpl never.
Opaque LargeTree.ltake_tree LargeTree.LFUEL.

Section AllocTree.

(* One invocation: the requested payload length, and the free-list base
   address. *)
Variables len fbase : Z.

(* Machine state: the four scratch locals, the bump global, linear-memory
   pages, and memory. *)
Record A := mkA { abase : Z; anext : Z; awant : Z; ahead : Z;
                  agh : Z; apages : Z; am : Mem }.

Inductive aexpr : Type :=
  | AC (z : Z)
  | ALen | ABase | ANext | AWant | AHead
  | AGHeap | AMemSize
  | AAdd (a b : aexpr)
  | ASub (a b : aexpr)
  | ALand (a b : aexpr)
  | AShl (a b : aexpr)
  | AShrU (a b : aexpr)
  | AClz (a : aexpr)
  | ALtU (a b : aexpr)
  | ALeU (a b : aexpr)
  | AGtU (a b : aexpr)
  | ALoad (a : aexpr).

Fixpoint aev (e : aexpr) (c : A) : Z :=
  match e with
  | AC z => z
  | ALen => len
  | ABase => abase c
  | ANext => anext c
  | AWant => awant c
  | AHead => ahead c
  | AGHeap => agh c
  | AMemSize => apages c
  | AAdd a b => aev a c + aev b c
  | ASub a b => aev a c - aev b c
  | ALand a b => Z.land (aev a c) (aev b c)
  | AShl a b => Z.shiftl (aev a c) (aev b c)
  | AShrU a b => Z.shiftr (aev a c) (aev b c)
  | AClz a => clz32 (aev a c)
  | ALtU a b => if Z.ltb (aev a c) (aev b c) then 1 else 0
  | ALeU a b => if Z.leb (aev a c) (aev b c) then 1 else 0
  | AGtU a b => if Z.ltb (aev b c) (aev a c) then 1 else 0
  | ALoad a => am c (aev a c)
  end.

Inductive astmt : Type :=
  | ASetBase (e : aexpr)
  | ASetNext (e : aexpr)
  | ASetWant (e : aexpr)
  | ASetHead (e : aexpr)
  | ASetGHeap (e : aexpr)
  | AStore (addr v : aexpr)
  | AIf (cond : aexpr) (body : list astmt)
  | AIfElse (cond : aexpr) (th el : list astmt)
  | SLTake (ss : list LargeTree.lstmt)   (* an inlined loop tree: the large-list take *)
  | ARetV (e : aexpr)
  | SGrow    (* the abstract grow step (see the header) *)
  | SOom.    (* the abstract C-197 abort (the wrap guard's body) *)

(* Outcome: fell through, or returned a value. *)
Inductive aout : Type :=
  | AFall (c : A)
  | ARet (v : Z) (c : A)
  | AAbort.   (* the defined out-of-memory exit: nothing is returned *)

(* Grow's abstract semantics: enough pages appear (the policy is
   behavior-free); nothing else moves. *)
Definition grow_sem (c : A) : A :=
  mkA (abase c) (anext c) (awant c) (ahead c) (agh c)
      (anext c) (am c).

Fixpoint astep (s : astmt) (c : A) {struct s} : aout :=
  match s with
  | ASetBase e => AFall (mkA (aev e c) (anext c) (awant c) (ahead c)
                             (agh c) (apages c) (am c))
  | ASetNext e => AFall (mkA (abase c) (aev e c) (awant c) (ahead c)
                             (agh c) (apages c) (am c))
  | ASetWant e => AFall (mkA (abase c) (anext c) (aev e c) (ahead c)
                             (agh c) (apages c) (am c))
  | ASetHead e => AFall (mkA (abase c) (anext c) (awant c) (aev e c)
                             (agh c) (apages c) (am c))
  | ASetGHeap e => AFall (mkA (abase c) (anext c) (awant c) (ahead c)
                              (aev e c) (apages c) (am c))
  | AStore a v => AFall (mkA (abase c) (anext c) (awant c) (ahead c)
                             (agh c) (apages c)
                             (upd (am c) (aev a c) (aev v c)))
  | ARetV e => ARet (aev e c) c
  | SGrow => AFall (grow_sem c)
  | SOom => AAbort
  | SLTake ss =>
      match LargeTree.ltake_run_of ss len (abase c) (anext c) (awant c) (ahead c) (am c) (agh c) with
      | LargeTree.RRet q s' =>
          ARet q (mkA (LargeTree.loc s' 1) (LargeTree.loc s' 2) (LargeTree.loc s' 3)
                      (LargeTree.loc s' 4) (LargeTree.gh s') (apages c) (LargeTree.mem s'))
      | LargeTree.RNorm s' =>
          AFall (mkA (LargeTree.loc s' 1) (LargeTree.loc s' 2) (LargeTree.loc s' 3)
                     (LargeTree.loc s' 4) (LargeTree.gh s') (apages c) (LargeTree.mem s'))
      | LargeTree.RFuel => AAbort
      end
  | AIfElse e th el =>
      (fix runl (ss : list astmt) (c0 : A) {struct ss} : aout :=
         match ss with
         | [] => AFall c0
         | s' :: r =>
             match astep s' c0 with
             | AFall c' => runl r c'
             | o => o
             end
         end) (if Z.eqb (aev e c) 0 then el else th) c
  | AIf e body =>
      if Z.eqb (aev e c) 0 then AFall c
      else
        (fix runl (ss : list astmt) (c0 : A) {struct ss} : aout :=
           match ss with
           | [] => AFall c0
           | s' :: r =>
               match astep s' c0 with
               | AFall c' => runl r c'
               | o => o
               end
           end) body c
  end.

Fixpoint arun (ss : list astmt) (c : A) : aout :=
  match ss with
  | [] => AFall c
  | s :: r =>
      match astep s c with
      | AFall c' => arun r c'
      | o => o
      end
  end.

(* ── `$alloc` — emit_alloc, 1:1 (literals: 12 = PAYLOAD, 15 = PAYLOAD+3,
      16 = the clamp/class count, 0/4/8 = RC/LEN/CAP offsets; the class
      slot is `fbase + (class << 2)`; `16 << 15` is the largest class
      capacity; the OOM body is the abstract `SGrow` per the header). ── *)
Definition alloc_body : list astmt :=
  [ (* want = (len + 15) & -4; clamp to >= 16 *)
    ASetWant (ALand (AAdd ALen (AC 15)) (AC (-4)));
    (* the length-wrap guard (#4396): a want below its len is the i32 sum
       having wrapped *)
    AIf (ALtU AWant ALen) [ SOom ];
    AIf (ALtU AWant (AC 16)) [ ASetWant (AC 16) ];
    (* next = 28 - clz(want - 1)  — the ceil class *)
    ASetNext (ASub (AC 28) (AClz (ASub AWant (AC 1))));
    AIfElse (ALtU ANext (AC 13))
      [ (* next = the class slot ADDRESS *)
        ASetNext (AAdd (AShl ANext (AC 2)) (AC fbase));
        ASetHead (ALoad ANext);
        AIf AHead
          [ (* pop: slot := head.payload[0]; header rc/len/cap; return *)
            AStore ANext (ALoad (AAdd AHead (AC 12)));
            AStore AHead (AC 1);
            AStore (AAdd AHead (AC 4)) ALen;
            AStore (AAdd AHead (AC 8))
                   (ASub (AShl (AC 16)
                               (AShrU (ASub ANext (AC fbase)) (AC 2)))
                         (AC 12));
            ARetV AHead ];
        (* freelist miss: class-round the bump request *)
        ASetNext (ASub (AC 28) (AClz (ASub AWant (AC 1))));
        ASetWant (AShl (AC 16) ANext);
        SLTake LargeTree.ltake_tree ]
      [ (* above the class table: the exact-size large list (#3348) *)
        SLTake LargeTree.ltake_tree ];
    (* bump *)
    ASetBase AGHeap;
    ASetNext (ALand (AAdd (AAdd (AAdd ABase (AC 12)) ALen) (AC 3)) (AC (-4)));
    AIf (ALeU AWant (AC 65536))
      [ ASetNext (AAdd ABase AWant) ];
    (* the wrap guard: a frontier below its base is the i32 having wrapped *)
    AIf (ALtU ANext ABase) [ SOom ];
    AIf (AGtU ANext (AShl AMemSize (AC 16))) [ SGrow ];
    AStore ABase (AC 1);
    AStore (AAdd ABase (AC 4)) ALen;
    AStore (AAdd ABase (AC 8)) (ASub AWant (AC 12));
    ASetGHeap ANext;
    ARetV ABase ].

Definition run_alloc (c : A) : aout := arun alloc_body c.

(* Restricted reduction, as in slice 1. *)
Ltac acbn :=
  cbn -[Z.ltb Z.geb Z.leb Z.eqb Z.land Z.shiftl Z.shiftr Z.add Z.sub
        Z.mul Z.opp Z.pow clz32].

(* Fold the literal comparisons a guard replacement leaves behind —
   fold, replace, fold again, to a progress fixpoint. *)
Ltac lit :=
  acbn;
  repeat progress
    (try (replace (0 =? 0) with true by reflexivity);
     try (replace (1 =? 0) with false by reflexivity);
     acbn).

(* ══ THE TAKE PATH ═════════════════════════════════════════════════════ *)

(* When the computed class's list holds a head, `$alloc` pops it: the
   returned block IS the head, the slot receives the head's next pointer
   (the unlink — `$free`'s push inverted), and the header carries
   rc = 1, len, and cap = 16*2^class - 12 — EXACTLY the cap shape
   `dec_unique_files_take_class` consumes, closing the reuse cycle. *)
Theorem alloc_pops_filed_head : forall c w cl slot h,
  w = Z.land (len + 15) (-4) ->
  16 <= w ->
  cl = class_of w ->
  cl < 13 ->
  slot = fbase + 4 * cl ->
  h = am c slot ->
  h <> 0 ->
  run_alloc c
  = ARet h
      (mkA (abase c) slot w h (agh c) (apages c)
           (upd (upd (upd (upd (am c)
                                slot (am c (h + 12)))
                          h 1)
                     (h + 4) len)
                (h + 8) (16 * 2 ^ cl - 12))).
Proof.
  intros c w cl slot h Hw H16 Hcl Hcl16 Hslot Hh Hnz.
  assert (Hnn : 0 <= cl) by (rewrite Hcl; apply class_nonneg; exact H16).
  unfold run_alloc, alloc_body.
  acbn.
  rewrite <- Hw.
  rewrite (want_covers_len len w Hw H16). lit.
  replace (w <? 16) with false by (symmetry; apply Z.ltb_ge; exact H16).
  lit.
  replace (28 - clz32 (w - 1) <? 13) with true.
  2:{ symmetry. apply Z.ltb_lt.
      rewrite Hcl, class_of_log2 in Hcl16. unfold class_of. unfold clz32.
      lia. }
  lit.
  (* the slot address computed by the tree equals `fbase + 4*cl` *)
  assert (Hsl : Z.shiftl (28 - clz32 (w - 1)) 2 + fbase = slot).
  { rewrite Hslot, Hcl, class_of_log2.
    rewrite Z.shiftl_mul_pow2 by lia.
    unfold class_of, clz32. lia. }
  rewrite Hsl.
  rewrite <- Hh.
  replace (h =? 0) with false by (symmetry; apply Z.eqb_neq; exact Hnz).
  lit.
  (* the cap expression recomputes the class from the slot address *)
  assert (Hcap : 16 * 2 ^ cl - 12
                 = Z.shiftl 16 (Z.shiftr (slot - fbase) 2) - 12).
  { rewrite Hslot.
    replace (fbase + 4 * cl - fbase) with (4 * cl) by lia.
    replace (4 * cl) with (cl * 2 ^ 2) by lia.
    rewrite Z.shiftr_div_pow2 by lia.
    rewrite Z.div_mul by lia.
    rewrite Z.shiftl_mul_pow2 by lia.
    lia. }
  rewrite <- Hcap.
  reflexivity.
Qed.

(* ══ THE BUMP PATH ═════════════════════════════════════════════════════ *)

Lemma class_prefix_args : forall w cl,
  16 <= w -> cl = class_of w ->
  28 - clz32 (w - 1) = cl /\ Z.shiftl 16 cl = 16 * 2 ^ cl /\ 0 <= cl.
Proof.
  intros w cl H16 Hcl.
  assert (Hnn : 0 <= cl) by (rewrite Hcl; apply class_nonneg; exact H16).
  split; [ rewrite Hcl, class_of_log2; unfold clz32; lia | ].
  split; [ rewrite Z.shiftl_mul_pow2 by exact Hnn; reflexivity | exact Hnn ].
Qed.

Theorem alloc_class_hit : forall c w cl q s',
  w = Z.land (len + 15) (-4) ->
  16 <= w ->
  cl = class_of w ->
  cl < 13 ->
  am c (fbase + 4 * cl) = 0 ->
  LargeTree.ltake_run len (abase c) cl (16 * 2 ^ cl) 0 (am c) (agh c)
    = LargeTree.RRet q s' ->
  run_alloc c
  = ARet q (mkA (LargeTree.loc s' 1) (LargeTree.loc s' 2) (LargeTree.loc s' 3)
                (LargeTree.loc s' 4) (LargeTree.gh s') (apages c) (LargeTree.mem s')).
Proof.
  intros c w cl q s' Hw H16 Hcl Hcl16 Hempty Hrun.
  unfold LargeTree.ltake_run in Hrun.
  destruct (class_prefix_args w cl H16 Hcl) as [Hn [Hrw Hnn]].
  unfold run_alloc, alloc_body.
  acbn.
  rewrite <- Hw.
  rewrite (want_covers_len len w Hw H16). lit.
  replace (w <? 16) with false by (symmetry; apply Z.ltb_ge; exact H16).
  lit.
  rewrite Hn.
  replace (cl <? 13) with true by (symmetry; apply Z.ltb_lt; exact Hcl16).
  lit.
  replace (Z.shiftl cl 2 + fbase) with (fbase + 4 * cl)
    by (rewrite Z.shiftl_mul_pow2 by lia; lia).
  rewrite Hempty.
  lit.
  rewrite Hn, Hrw.
  rewrite Hrun.
  reflexivity.
Qed.

Theorem alloc_class_bump : forall c w cl s',
  w = Z.land (len + 15) (-4) ->
  16 <= w ->
  cl = class_of w ->
  cl < 13 ->
  am c (fbase + 4 * cl) = 0 ->
  LargeTree.ltake_run len (abase c) cl (16 * 2 ^ cl) 0 (am c) (agh c)
    = LargeTree.RNorm s' ->
  LargeTree.loc s' 3 = 16 * 2 ^ cl ->
  LargeTree.gh s' + 16 * 2 ^ cl <= Z.shiftl (apages c) 16 ->
  run_alloc c
  = ARet (LargeTree.gh s')
      (mkA (LargeTree.gh s') (LargeTree.gh s' + 16 * 2 ^ cl) (16 * 2 ^ cl)
           (LargeTree.loc s' 4) (LargeTree.gh s' + 16 * 2 ^ cl) (apages c)
           (upd (upd (upd (LargeTree.mem s') (LargeTree.gh s') 1)
                     (LargeTree.gh s' + 4) len)
                (LargeTree.gh s' + 8) (16 * 2 ^ cl - 12))).
Proof.
  intros c w cl s' Hw H16 Hcl Hcl16 Hempty Hrun Hw' Hfit.
  unfold LargeTree.ltake_run in Hrun.
  destruct (class_prefix_args w cl H16 Hcl) as [Hn [Hrw Hnn]].
  assert (Hpos : 0 < 2 ^ cl) by (apply Z.pow_pos_nonneg; lia).
  unfold run_alloc, alloc_body.
  acbn.
  rewrite <- Hw.
  rewrite (want_covers_len len w Hw H16). lit.
  replace (w <? 16) with false by (symmetry; apply Z.ltb_ge; exact H16).
  lit.
  rewrite Hn.
  replace (cl <? 13) with true by (symmetry; apply Z.ltb_lt; exact Hcl16).
  lit.
  replace (Z.shiftl cl 2 + fbase) with (fbase + 4 * cl)
    by (rewrite Z.shiftl_mul_pow2 by lia; lia).
  rewrite Hempty.
  lit.
  rewrite Hn, Hrw.
  rewrite Hrun.
  acbn.
  rewrite Hw'.
  replace (16 * 2 ^ cl <=? 65536) with true.
  2:{ symmetry. apply Z.leb_le.
      assert (2 ^ cl <= 2 ^ 12) by (apply Z.pow_le_mono_r; lia).
      lia. }
  lit.
  replace (LargeTree.gh s' + 16 * 2 ^ cl <? LargeTree.gh s') with false
    by (symmetry; apply Z.ltb_ge; lia).
  lit.
  replace (Z.shiftl (apages c) 16 <? LargeTree.gh s' + 16 * 2 ^ cl) with false
    by (symmetry; apply Z.ltb_ge; exact Hfit).
  lit.
  reflexivity.
Qed.

(* ══ THE LARGE PATH (#3348) ════════════════════════════════════════════
   Above the class table `$alloc` first runs the large-list take
   (LargeTree.ltake_tree; `LargeTree.ltake_run_spec` says what it does on
   a well-formed list). A hit is returned as is; otherwise the bump
   proceeds from the (possibly lowered) frontier by the EXACT want. *)

Lemma large_class_guard : forall w,
  16 <= w -> 13 <= class_of w ->
  (28 - clz32 (w - 1) <? 13) = false /\ (w <=? 65536) = false.
Proof.
  intros w H16 Hc. split.
  - apply Z.ltb_ge. unfold class_of in Hc. exact Hc.
  - apply Z.leb_gt. rewrite class_of_log2 in Hc.
    assert (H : 2 ^ 16 <= w - 1).
    { assert (Hl : 16 <= Z.log2 (w - 1)) by lia.
      apply Z.log2_le_pow2 in Hl; [ exact Hl | lia ]. }
    lia.
Qed.

Theorem alloc_large_hit : forall c w q s',
  w = Z.land (len + 15) (-4) ->
  16 <= w ->
  13 <= class_of w ->
  LargeTree.ltake_run len (abase c) (28 - clz32 (w - 1)) w (ahead c) (am c) (agh c)
    = LargeTree.RRet q s' ->
  run_alloc c
  = ARet q (mkA (LargeTree.loc s' 1) (LargeTree.loc s' 2) (LargeTree.loc s' 3)
                (LargeTree.loc s' 4) (LargeTree.gh s') (apages c) (LargeTree.mem s')).
Proof.
  intros c w q s' Hw H16 Hc Hrun. unfold LargeTree.ltake_run in Hrun.
  destruct (large_class_guard w H16 Hc) as [Hg1 _].
  unfold run_alloc, alloc_body. acbn. rewrite <- Hw.
  rewrite (want_covers_len len w Hw H16). lit.
  replace (w <? 16) with false by (symmetry; apply Z.ltb_ge; exact H16).
  lit. rewrite Hg1. lit. rewrite Hrun. reflexivity.
Qed.

Theorem alloc_large_bump : forall c w s',
  w = Z.land (len + 15) (-4) ->
  16 <= w ->
  13 <= class_of w ->
  LargeTree.ltake_run len (abase c) (28 - clz32 (w - 1)) w (ahead c) (am c) (agh c)
    = LargeTree.RNorm s' ->
  LargeTree.loc s' 3 = w ->
  let g := LargeTree.gh s' in
  let nx := Z.land (g + 12 + len + 3) (-4) in
  g <= nx ->
  nx <= Z.shiftl (apages c) 16 ->
  run_alloc c
  = ARet g (mkA g nx w (LargeTree.loc s' 4) nx (apages c)
               (upd (upd (upd (LargeTree.mem s') g 1) (g + 4) len) (g + 8) (w - 12))).
Proof.
  intros c w s' Hw H16 Hc Hrun Hw' g nx Hwrap Hfit. unfold LargeTree.ltake_run in Hrun.
  destruct (large_class_guard w H16 Hc) as [Hg1 Hg2].
  unfold run_alloc, alloc_body. acbn. rewrite <- Hw.
  rewrite (want_covers_len len w Hw H16). lit.
  replace (w <? 16) with false by (symmetry; apply Z.ltb_ge; exact H16).
  lit. rewrite Hg1. lit. rewrite Hrun. acbn. rewrite Hw'. rewrite Hg2. lit.
  fold g. fold nx.
  replace (nx <? g) with false by (symmetry; apply Z.ltb_ge; exact Hwrap).
  lit.
  replace (Z.shiftl (apages c) 16 <? nx) with false by (symmetry; apply Z.ltb_ge; exact Hfit).
  lit. reflexivity.
Qed.

End AllocTree.
