(* Almide trust spine — the two rotations of the keyed table's tree, as they
   ship.

   A map's block holds its tree in 16-byte slots: slot `i` of the block at
   `t` is at `t + 16 * i`, and holds, at +40 and +44, the slots of its two
   children and, at +48, its height. The two routines that rotate a node
   with one of its children are the same 103 instructions but for which of
   the two child fields is which: no branch, no loop, no call.

   `rot_tree a b` is that list, `a` the field of the child that comes up and
   `b` the field through which it takes the node as its child (44 and 40 for
   the one routine, 40 and 44 for the other). What is proved of it, on the
   reference run of GuardWasmRef.v (bytes of memory, 32-bit arithmetic):

     rot_ends    every run that ends in a state, from an empty stack, leaves
                 on the stack the slot read from the node's field `a`, and
                 the memory `rot_mem`: the four words written, one after
                 another, each with the value named there; the globals and
                 the count of calls as they were (it makes no call).
     rot_halts   with more fuel than it has instructions, the run ends in a
                 state: it does not trap, and does not go on.
     rot_frame   outside the four words -- the node's field `a` and height,
                 the child's field `b` and height -- every byte is as it was.
     rot_words   when the node and the child are two slots, and the three
                 subtrees that hang off them are neither: the child's field
                 `b` holds the node, the node's field `a` holds what the
                 child's field `b` held, the other two child fields are as
                 they were, and BOTH height fields are one more than the
                 taller of the heights of their two children, as all of those
                 stand in the memory at the end.

   NOT SAID: that the slots are slots of a tree, that the block is live, or
   that the addresses are in the memory's bounds (the reference run has no
   bounds). Nothing about the callers. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy.
Import ListNotations.
Open Scope Z_scope.

(* ══ A WORD STORED, AND READ AGAIN ══════════════════════════════════════ *)

(* The four bytes of a number, read back, are the number as 32 bits hold it. *)
Lemma word_at : forall m a v, mle (mstore m 4 a v) 4 a = v mod M32.
Proof.
  intros m a v. cbn [mle]. unfold mbyte, mstore.
  replace ((a <=? a) && (a <? a + 4)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace ((a <=? a + 1) && (a + 1 <? a + 4)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace ((a <=? a + 1 + 1) && (a + 1 + 1 <? a + 4)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace ((a <=? a + 1 + 1 + 1) && (a + 1 + 1 + 1 <? a + 4)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace (a - a) with 0 by lia. replace (a + 1 - a) with 1 by lia.
  replace (a + 1 + 1 - a) with 2 by lia. replace (a + 1 + 1 + 1 - a) with 3 by lia.
  rewrite !Z.mod_mod by lia.
  change (256 ^ 0) with 1. change (256 ^ 1) with 256. change (256 ^ 2) with 65536. change (256 ^ 3) with 16777216.
  rewrite Z.div_1_r.
  pose proof (Z.div_mod v 256 ltac:(lia)) as D0. pose proof (Z.mod_pos_bound v 256 ltac:(lia)) as B0.
  pose proof (Z.div_mod (v / 256) 256 ltac:(lia)) as D1. pose proof (Z.mod_pos_bound (v / 256) 256 ltac:(lia)) as B1.
  pose proof (Z.div_mod (v / 256 / 256) 256 ltac:(lia)) as D2.
  pose proof (Z.mod_pos_bound (v / 256 / 256) 256 ltac:(lia)) as B2.
  pose proof (Z.div_mod (v / 256 / 256 / 256) 256 ltac:(lia)) as D3.
  pose proof (Z.mod_pos_bound (v / 256 / 256 / 256) 256 ltac:(lia)) as B3.
  replace (v / 65536) with (v / 256 / 256) by (rewrite Z.div_div by lia; reflexivity).
  replace (v / 16777216) with (v / 256 / 256 / 256) by (rewrite !Z.div_div by lia; reflexivity).
  apply (Z.mod_unique v M32 (v / 256 / 256 / 256 / 256)); unfold M32; [left |]; lia.
Qed.

(* A word that the stored one does not touch reads as it did. *)
Lemma word_out : forall m a v x, x + 4 <= a \/ a + 4 <= x -> mle (mstore m 4 a v) 4 x = mle m 4 x.
Proof.
  intros m a v x H. cbn [mle]. unfold mbyte.
  rewrite !stored_out by lia. reflexivity.
Qed.

Definition word (m : Z -> Z) (x : Z) : Z := mle m 4 x.

Lemma wat : forall m A v, word (mstore m 4 A v) A = v mod M32.
Proof. intros m A v. exact (word_at m A v). Qed.

Lemma wout : forall m A v B, B + 4 <= A \/ A + 4 <= B -> word (mstore m 4 A v) B = word m B.
Proof. intros m A v B H. exact (word_out m A v B H). Qed.

Lemma word_range : forall m x, 0 <= word m x < M32.
Proof. intros m x. exact (mload32_range m x). Qed.

Section Rot.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* ── the routine, in six runs of instructions ── *)

(* the child that comes up, read into local 2 *)
Definition segY (a : Z) : list (nat * plain) :=
  [(0%nat, QGet 0); (2%nat, QGet 1); (4%nat, QConst 4); (6%nat, QBin 116); (7%nat, QBin 106);
   (8%nat, QLoad 40 a); (11%nat, QSet 2)].

Definition segS1 (a b : Z) : list (nat * plain) :=
  [(13%nat, QGet 0); (15%nat, QGet 1); (17%nat, QConst 4); (19%nat, QBin 116); (20%nat, QBin 106);
   (21%nat, QGet 0); (23%nat, QGet 2); (25%nat, QConst 4); (27%nat, QBin 116); (28%nat, QBin 106);
   (29%nat, QLoad 40 b); (32%nat, QStore 54 a)].

Definition segS2 (b : Z) : list (nat * plain) :=
  [(35%nat, QGet 0); (37%nat, QGet 2); (39%nat, QConst 4); (41%nat, QBin 116); (42%nat, QBin 106);
   (43%nat, QGet 1); (45%nat, QStore 54 b)].

Definition segH1 : list (nat * plain) :=
  [(48%nat, QGet 0); (50%nat, QGet 1); (52%nat, QConst 4); (54%nat, QBin 116); (55%nat, QBin 106);
   (56%nat, QLoad 40 40); (59%nat, QConst 4); (61%nat, QBin 116); (62%nat, QGet 0); (64%nat, QBin 106);
   (65%nat, QLoad 40 48); (68%nat, QSet 3); (70%nat, QGet 0); (72%nat, QGet 1); (74%nat, QConst 4);
   (76%nat, QBin 116); (77%nat, QBin 106); (78%nat, QLoad 40 44); (81%nat, QConst 4);
   (83%nat, QBin 116); (84%nat, QGet 0); (86%nat, QBin 106); (87%nat, QLoad 40 48); (90%nat, QSet 4);
   (92%nat, QGet 0); (94%nat, QGet 1); (96%nat, QConst 4); (98%nat, QBin 116); (99%nat, QBin 106);
   (100%nat, QGet 3); (102%nat, QGet 4); (104%nat, QGet 3); (106%nat, QGet 4); (108%nat, QBin 75);
   (109%nat, QSelect); (110%nat, QConst 1); (112%nat, QBin 106); (113%nat, QStore 54 48)].

Definition segH2 : list (nat * plain) :=
  [(116%nat, QGet 0); (118%nat, QGet 2); (120%nat, QConst 4); (122%nat, QBin 116); (123%nat, QBin 106);
   (124%nat, QLoad 40 40); (127%nat, QConst 4); (129%nat, QBin 116); (130%nat, QGet 0);
   (132%nat, QBin 106); (133%nat, QLoad 40 48); (136%nat, QSet 3); (138%nat, QGet 0);
   (140%nat, QGet 2); (142%nat, QConst 4); (144%nat, QBin 116); (145%nat, QBin 106);
   (146%nat, QLoad 40 44); (149%nat, QConst 4); (151%nat, QBin 116); (152%nat, QGet 0);
   (154%nat, QBin 106); (155%nat, QLoad 40 48); (158%nat, QSet 4); (160%nat, QGet 0);
   (162%nat, QGet 2); (164%nat, QConst 4); (166%nat, QBin 116); (167%nat, QBin 106); (168%nat, QGet 3);
   (170%nat, QGet 4); (172%nat, QGet 3); (174%nat, QGet 4); (176%nat, QBin 75); (177%nat, QSelect);
   (178%nat, QConst 1); (180%nat, QBin 106); (181%nat, QStore 54 48)].

Definition segR : list (nat * plain) :=
  [(184%nat, QGet 2)].

Definition rot_seg (a b : Z) : list (nat * plain) :=
  segY a ++ segS1 a b ++ segS2 b ++ segH1 ++ segH2 ++ segR.

Definition rot_tree (a b : Z) : list node := plains_of (rot_seg a b).

(* ── what it computes ── *)

(* The address of slot `i` of the block at `t`, as the routine computes it
   (`t + (i << 4)`), and as it computes it for a slot it has just read
   (`(i << 4) + t`). *)
Definition slot (t i : Z) : Z := (u32 t + u32 ((u32 i * 2 ^ (u32 4 mod 32)) mod M32)) mod M32.
Definition slot' (t i : Z) : Z := (u32 ((u32 i * 2 ^ (u32 4 mod 32)) mod M32) + u32 t) mod M32.

(* The taller of two heights (`select` on an unsigned comparison). *)
Definition taller (h3 h4 : Z) : Z := if u32 (if u32 h4 <? u32 h3 then 1 else 0) =? 0 then h4 else h3.

(* The heights of slot `i`'s two children, and one more than the taller. *)
Definition hgt3 (m : Z -> Z) (t i : Z) : Z := word m (u32 (slot' t (word m (u32 (slot t i) + 40))) + 48).
Definition hgt4 (m : Z -> Z) (t i : Z) : Z := word m (u32 (slot' t (word m (u32 (slot t i) + 44))) + 48).
Definition height_of (m : Z -> Z) (t i : Z) : Z :=
  (u32 (taller (hgt3 m t i) (hgt4 m t i)) + u32 1) mod M32.

Lemma segY_steps : forall a loc st mem glo ev,
  psteps uo bo (segY a) (mkC loc st mem glo ev)
  = Some (mkC (upd_loc loc 2 (word mem (u32 (slot (loc 0) (loc 1)) + a))) st mem glo ev).
Proof. reflexivity. Qed.

Lemma segS1_steps : forall a b loc st mem glo ev,
  psteps uo bo (segS1 a b) (mkC loc st mem glo ev)
  = Some (mkC loc st
              (mstore mem 4 (u32 (slot (loc 0) (loc 1)) + a) (word mem (u32 (slot (loc 0) (loc 2)) + b)))
              glo ev).
Proof. reflexivity. Qed.

Lemma segS2_steps : forall b loc st mem glo ev,
  psteps uo bo (segS2 b) (mkC loc st mem glo ev)
  = Some (mkC loc st (mstore mem 4 (u32 (slot (loc 0) (loc 2)) + b) (loc 1)) glo ev).
Proof. reflexivity. Qed.

Ltac seg_norm sg :=
  cbv beta iota zeta delta [psteps pstep1 sg snd fst cstk cloc cmem cglo cev with_stk bsem GuardPath.bsem usem
    GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb height_of hgt3 hgt4 taller word slot slot'].

Lemma segH1_steps : forall loc st mem glo ev,
  psteps uo bo segH1 (mkC loc st mem glo ev)
  = Some (mkC (upd_loc (upd_loc loc 3 (hgt3 mem (loc 0) (loc 1))) 4 (hgt4 mem (loc 0) (loc 1))) st
              (mstore mem 4 (u32 (slot (loc 0) (loc 1)) + 48) (height_of mem (loc 0) (loc 1))) glo ev).
Proof. intros loc st mem glo ev. seg_norm segH1. reflexivity. Qed.

Lemma segH2_steps : forall loc st mem glo ev,
  psteps uo bo segH2 (mkC loc st mem glo ev)
  = Some (mkC (upd_loc (upd_loc loc 3 (hgt3 mem (loc 0) (loc 2))) 4 (hgt4 mem (loc 0) (loc 2))) st
              (mstore mem 4 (u32 (slot (loc 0) (loc 2)) + 48) (height_of mem (loc 0) (loc 2))) glo ev).
Proof. intros loc st mem glo ev. seg_norm segH2. reflexivity. Qed.

(* ── the six, one after another ── *)

Lemma psteps_app : forall p q s s1,
  psteps uo bo p s = Some s1 -> psteps uo bo (p ++ q) s = psteps uo bo q s1.
Proof.
  induction p as [|pi p IH]; intros q s s1 H; cbn [psteps app] in *.
  - injection H as <-. reflexivity.
  - destruct (pstep1 uo bo (snd pi) s) as [s2|]; [exact (IH q s2 s1 H) | discriminate H].
Qed.

(* The child that comes up. *)
Definition rot_y (a : Z) (m : Z -> Z) (t x : Z) : Z := word m (u32 (slot t x) + a).

(* The memory after each of the four stores. *)
Definition rot_m1 (a b : Z) (m : Z -> Z) (t x : Z) : Z -> Z :=
  mstore m 4 (u32 (slot t x) + a) (word m (u32 (slot t (rot_y a m t x)) + b)).
Definition rot_m2 (a b : Z) (m : Z -> Z) (t x : Z) : Z -> Z :=
  mstore (rot_m1 a b m t x) 4 (u32 (slot t (rot_y a m t x)) + b) x.
Definition rot_m3 (a b : Z) (m : Z -> Z) (t x : Z) : Z -> Z :=
  mstore (rot_m2 a b m t x) 4 (u32 (slot t x) + 48) (height_of (rot_m2 a b m t x) t x).
Definition rot_mem (a b : Z) (m : Z -> Z) (t x : Z) : Z -> Z :=
  mstore (rot_m3 a b m t x) 4 (u32 (slot t (rot_y a m t x)) + 48)
         (height_of (rot_m3 a b m t x) t (rot_y a m t x)).

(* The locals it leaves: the child in 2, the last two heights read in 3 and 4. *)
Definition rot_loc (a b : Z) (loc mem : Z -> Z) : Z -> Z :=
  upd_loc (upd_loc (upd_loc (upd_loc (upd_loc loc 2 (rot_y a mem (loc 0) (loc 1)))
    3 (hgt3 (rot_m2 a b mem (loc 0) (loc 1)) (loc 0) (loc 1)))
    4 (hgt4 (rot_m2 a b mem (loc 0) (loc 1)) (loc 0) (loc 1)))
    3 (hgt3 (rot_m3 a b mem (loc 0) (loc 1)) (loc 0) (rot_y a mem (loc 0) (loc 1))))
    4 (hgt4 (rot_m3 a b mem (loc 0) (loc 1)) (loc 0) (rot_y a mem (loc 0) (loc 1))).

(* On whatever the stack held: the routine's value goes on top of it. *)
Lemma rot_steps : forall a b loc st mem glo ev,
  psteps uo bo (rot_seg a b) (mkC loc st mem glo ev)
  = Some (mkC (rot_loc a b loc mem) (rot_y a mem (loc 0) (loc 1) :: st) (rot_mem a b mem (loc 0) (loc 1)) glo ev).
Proof.
  intros a b loc st mem glo ev. unfold rot_seg.
  rewrite (psteps_app _ _ _ _ (segY_steps a loc st mem glo ev)).
  rewrite (psteps_app _ _ _ _ (segS1_steps a b _ st mem glo ev)).
  rewrite (psteps_app _ _ _ _ (segS2_steps b _ st _ glo ev)).
  rewrite (psteps_app _ _ _ _ (segH1_steps _ st _ glo ev)).
  rewrite (psteps_app _ _ _ _ (segH2_steps _ st _ glo ev)).
  cbv beta iota zeta delta [psteps pstep1 segR snd fst cstk cloc cmem cglo cev with_stk upd_loc Z.eqb Pos.eqb
    rot_loc rot_y rot_mem rot_m3 rot_m2 rot_m1].
  reflexivity.
Qed.

(* ── every run that ends in a state ── *)

(* Entered on any stack (as a function called from another is, in an
   execution that follows its calls): the value goes on top of it. *)
Theorem rot_ends_on : forall a b f s tr o,
  run uo bo O f (rot_tree a b) s = (tr, o) ->
  forall s', outst o s' ->
    cstk s' = rot_y a (cmem s) (cloc s 0) (cloc s 1) :: cstk s
    /\ cmem s' = rot_mem a b (cmem s) (cloc s 0) (cloc s 1)
    /\ cglo s' = cglo s /\ cev s' = cev s.
Proof.
  intros a b f [loc stk mem glo ev] tr o E s' Hs'.
  destruct (plains_end uo bo O (rot_seg a b) f _ tr o E) as [[-> | ->] | (s1 & Hp & ->)];
    [destruct Hs' | destruct Hs' |].
  rewrite rot_steps in Hp.
  pose proof (f_equal (fun o => match o with Some z => z | None => s1 end) Hp) as Hq. cbv beta iota in Hq.
  cbn [outst] in Hs'. subst s'. rewrite <- Hq. cbn [cstk cmem cglo cev cloc]. repeat split.
Qed.

Theorem rot_ends : forall a b f s tr o,
  run uo bo O f (rot_tree a b) s = (tr, o) -> cstk s = [] ->
  forall s', outst o s' ->
    cstk s' = [rot_y a (cmem s) (cloc s 0) (cloc s 1)]
    /\ cmem s' = rot_mem a b (cmem s) (cloc s 0) (cloc s 1)
    /\ cglo s' = cglo s /\ cev s' = cev s.
Proof.
  intros a b f s tr o E Hs s' Hs'. pose proof (rot_ends_on a b f s tr o E s' Hs') as H. rewrite Hs in H. exact H.
Qed.

(* ── and it ends in one ── *)

Lemma psteps_run : forall ps s s1,
  psteps uo bo ps s = Some s1 ->
  forall f, (length ps < f)%nat -> exists tr, run uo bo O f (plains_of ps) s = (tr, ONext s1).
Proof.
  induction ps as [|[p i] r IH]; intros s s1 H f Hf.
  - cbn [psteps] in H. injection H as <-. destruct f as [|f]; [cbn [length] in Hf; lia |]. exists []. reflexivity.
  - cbn [psteps snd] in H. destruct (pstep1 uo bo i s) as [s2|] eqn:E1; [| discriminate H].
    destruct f as [|f]; [lia |]. cbn [length] in Hf.
    destruct (IH s2 s1 H f ltac:(lia)) as (t2 & E2).
    exists ((p, s) :: t2). change (plains_of ((p, i) :: r)) with (NPlain p i :: plains_of r).
    cbn [run node_run]. rewrite E1. rewrite E2. reflexivity.
Qed.

Theorem rot_halts : forall a b s, cstk s = [] ->
  forall f, (103 < f)%nat -> exists tr s', run uo bo O f (rot_tree a b) s = (tr, ONext s').
Proof.
  intros a b [loc stk mem glo ev] Hs f Hf. cbn [cstk] in Hs. subst stk.
  destruct (psteps_run _ _ _ (rot_steps a b loc [] mem glo ev) f Hf) as (tr & E).
  exists tr. eexists. exact E.
Qed.

(* ── the bytes it leaves alone ── *)

Theorem rot_frame : forall a b m t x z,
  ~ (u32 (slot t x) + a <= z < u32 (slot t x) + a + 4) ->
  ~ (u32 (slot t (rot_y a m t x)) + b <= z < u32 (slot t (rot_y a m t x)) + b + 4) ->
  ~ (u32 (slot t x) + 48 <= z < u32 (slot t x) + 48 + 4) ->
  ~ (u32 (slot t (rot_y a m t x)) + 48 <= z < u32 (slot t (rot_y a m t x)) + 48 + 4) ->
  rot_mem a b m t x z = m z.
Proof.
  intros a b m t x z H1 H2 H3 H4. unfold rot_mem, rot_m3, rot_m2, rot_m1.
  rewrite !stored_out by assumption. reflexivity.
Qed.

(* ── the fields, as numbers ── *)

Lemma slot_range : forall t i, 0 <= slot t i < M32.
Proof. intros t i. unfold slot. apply Z.mod_pos_bound. unfold M32. lia. Qed.

Lemma u32_slot : forall t i, u32 (slot t i) = slot t i.
Proof. intros t i. unfold u32. apply Z.mod_small. apply slot_range. Qed.

Lemma slot'_eq : forall t i, slot' t i = slot t i.
Proof. intros t i. unfold slot', slot. rewrite Z.add_comm. reflexivity. Qed.

(* Every slot of a block is a multiple of sixteen from the block's address,
   as 32 bits hold it. *)
Lemma slot_form : forall t i, exists q, slot t i = 16 * q + u32 t mod 16.
Proof.
  intros t i. exists (slot t i / 16).
  assert (E : slot t i mod 16 = u32 t mod 16).
  { unfold slot. change (2 ^ (u32 4 mod 32)) with 16.
    assert (D : (16 | M32)) by (exists 268435456; reflexivity).
    rewrite <- (Znumtheory.Zmod_div_mod 16 M32 _ ltac:(lia) ltac:(unfold M32; lia) D).
    unfold u32 at 2. rewrite Z.mod_mod by (unfold M32; lia).
    rewrite Z.add_mod by lia.
    rewrite <- (Znumtheory.Zmod_div_mod 16 M32 (u32 i * 16) ltac:(lia) ltac:(unfold M32; lia) D).
    rewrite Z.mod_mul by lia. rewrite Z.add_0_r. rewrite Z.mod_mod by lia. reflexivity. }
  rewrite <- E. apply Z.div_mod. lia.
Qed.

Lemma height_of_eq : forall m t i,
  height_of m t i
  = (u32 (taller (word m (slot t (word m (slot t i + 40)) + 48)) (word m (slot t (word m (slot t i + 44)) + 48)))
     + u32 1) mod M32.
Proof. intros m t i. unfold height_of, hgt3, hgt4. rewrite !slot'_eq, !u32_slot. reflexivity. Qed.

Lemma height_of_small : forall m t i, height_of m t i mod M32 = height_of m t i.
Proof. intros m t i. unfold height_of. apply Z.mod_mod. unfold M32. lia. Qed.

(* The rotation, field by field: the node `x` and its child `y` at field `a`
   being two slots, and the three subtrees that hang off them -- `c`, which
   crosses from `y` to `x`, and the other child of each -- being neither. *)
Theorem rot_words : forall a b m t x,
  (a = 44 /\ b = 40) \/ (a = 40 /\ b = 44) ->
  let X := slot t x in
  let y := word m (X + a) in
  let Y := slot t y in
  let c := word m (Y + b) in
  let xo := word m (X + b) in
  let yo := word m (Y + a) in
  let m' := rot_mem a b m t x in
  X <> Y -> slot t c <> X -> slot t c <> Y -> slot t xo <> X -> slot t xo <> Y -> slot t yo <> Y ->
  word m' (Y + b) = u32 x
  /\ word m' (X + a) = c
  /\ word m' (X + b) = xo
  /\ word m' (Y + a) = yo
  /\ word m' (X + 48) = height_of m' t x
  /\ word m' (Y + 48) = height_of m' t y.
Proof.
  intros a b m t x Hab X y Y c xo yo m' P1 Pc1 Pc2 Po1 Po2 Py.
  destruct (slot_form t x) as [qx Hx]. destruct (slot_form t y) as [qy Hy].
  destruct (slot_form t c) as [qc Hc]. destruct (slot_form t xo) as [qo Ho]. destruct (slot_form t yo) as [qz Hz].
  fold X in Hx. fold Y in Hy.
  pose (m1 := mstore m 4 (X + a) c).
  pose (m2 := mstore m1 4 (Y + b) x).
  pose (m3 := mstore m2 4 (X + 48) (height_of m2 t x)).
  assert (Em : m' = mstore m3 4 (Y + 48) (height_of m3 t y)).
  { unfold m', rot_mem, rot_m3, rot_m2, rot_m1, rot_y. rewrite !u32_slot. reflexivity. }
  pose proof (word_range m (Y + b)) as Rc. fold c in Rc.
  (* the four child fields after the two stores of fields *)
  assert (F1 : word m2 (X + a) = c).
  { unfold m2. rewrite wout by (destruct Hab as [[-> ->] | [-> ->]]; lia).
    unfold m1. rewrite wat. apply Z.mod_small. exact Rc. }
  assert (F2 : word m2 (X + b) = xo).
  { unfold m2. rewrite wout by (destruct Hab as [[-> ->] | [-> ->]]; lia).
    unfold m1. rewrite wout by (destruct Hab as [[-> ->] | [-> ->]]; lia). reflexivity. }
  assert (F3 : word m2 (Y + a) = yo).
  { unfold m2. rewrite wout by (destruct Hab as [[-> ->] | [-> ->]]; lia).
    unfold m1. rewrite wout by (destruct Hab as [[-> ->] | [-> ->]]; lia). reflexivity. }
  assert (F4 : word m2 (Y + b) = u32 x).
  { unfold m2. rewrite wat. reflexivity. }
  (* the two stores of heights leave the child fields *)
  assert (K3 : forall A, A = X + 40 \/ A = X + 44 \/ A = Y + 40 \/ A = Y + 44 -> word m3 A = word m2 A).
  { intros A HA. unfold m3. apply wout. lia. }
  assert (K4 : forall A, A = X + 40 \/ A = X + 44 \/ A = Y + 40 \/ A = Y + 44 -> word m' A = word m2 A).
  { intros A HA. rewrite Em. rewrite wout by lia. exact (K3 A HA). }
  (* a height that is not the node's is not touched by the node's store; nor the child's by the child's *)
  assert (G3 : forall Z0 q, Z0 = 16 * q + u32 t mod 16 -> Z0 <> X -> word m3 (Z0 + 48) = word m2 (Z0 + 48)).
  { intros Z0 q HZ HN. unfold m3. apply wout. lia. }
  assert (G4 : forall Z0 q, Z0 = 16 * q + u32 t mod 16 -> Z0 <> Y -> word m' (Z0 + 48) = word m3 (Z0 + 48)).
  { intros Z0 q HZ HN. rewrite Em. apply wout. lia. }
  assert (Ea : (a = 44 /\ b = 40) \/ (a = 40 /\ b = 44)) by exact Hab.
  repeat split.
  - rewrite K4 by (destruct Hab as [[-> ->] | [-> ->]]; lia). exact F4.
  - rewrite K4 by (destruct Hab as [[-> ->] | [-> ->]]; lia). exact F1.
  - rewrite K4 by (destruct Hab as [[-> ->] | [-> ->]]; lia). exact F2.
  - rewrite K4 by (destruct Hab as [[-> ->] | [-> ->]]; lia). exact F3.
  - (* the node's height: stored from the memory before it; its children and their heights are the same after *)
    rewrite (G4 X qx Hx P1). unfold m3 at 1. rewrite wat, height_of_small.
    rewrite !height_of_eq. fold X.
    rewrite (K4 (X + 40)) by lia. rewrite (K4 (X + 44)) by lia.
    destruct Hab as [[-> ->] | [-> ->]]; rewrite F1, F2.
    + rewrite (G4 _ qo Ho Po2), (G3 _ qo Ho Po1), (G4 _ qc Hc Pc2), (G3 _ qc Hc Pc1). reflexivity.
    + rewrite (G4 _ qc Hc Pc2), (G3 _ qc Hc Pc1), (G4 _ qo Ho Po2), (G3 _ qo Ho Po1). reflexivity.
  - (* the child's height: stored last; its children are the node and its own other child *)
    rewrite Em at 1. rewrite wat, height_of_small.
    rewrite !height_of_eq. fold Y.
    rewrite (K4 (Y + 40)) by lia. rewrite (K4 (Y + 44)) by lia.
    rewrite (K3 (Y + 40)) by lia. rewrite (K3 (Y + 44)) by lia.
    destruct (slot_form t (u32 x)) as [qu Hu].
    assert (Su : slot t (u32 x) = X).
    { assert (Huu : u32 (u32 x) = u32 x) by (unfold u32; apply Z.mod_mod; unfold M32; lia).
      unfold X, slot. rewrite Huu. reflexivity. }
    destruct Hab as [[-> ->] | [-> ->]]; rewrite F3, F4.
    + rewrite Su. rewrite (G4 X qx Hx P1), (G4 _ qz Hz Py). reflexivity.
    + rewrite Su. rewrite (G4 _ qz Hz Py), (G4 X qx Hx P1). reflexivity.
Qed.

End Rot.

Print Assumptions rot_ends_on.
Print Assumptions rot_ends.
Print Assumptions rot_halts.
Print Assumptions rot_frame.
Print Assumptions rot_words.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS one of the two routines: the tree the kernel
   reads from the module's own bytes for that index is `rot_tree a (84 - a)`,
   `a` being 44 or 40 (the child that comes up is the one at +44, or the one
   at +40; the field it takes the node through is the other). *)
Definition module_rots (wasm : list Z) (f a : Z) : Prop :=
  (a = 44 \/ a = 40) /\ module_tree wasm f = Some (rot_tree a (84 - a)).

(* Of such a function, from a state with an empty stack: every run of its
   tree that ends in a state ends with the child's slot on the stack, the
   memory `rot_mem`, and the globals and the count of calls as they were;
   and with more than 103 of fuel the run does end in a state. *)
Theorem module_rot_ends : forall wasm f a,
  module_rots wasm f a ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s,
    cstk s = [] ->
    (forall tr o, run uo bo O fuel tree s = (tr, o) ->
       forall s', outst o s' ->
         cstk s' = [rot_y a (cmem s) (cloc s 0) (cloc s 1)]
         /\ cmem s' = rot_mem a (84 - a) (cmem s) (cloc s 0) (cloc s 1)
         /\ cglo s' = cglo s /\ cev s' = cev s)
    /\ ((103 < fuel)%nat -> exists tr s', run uo bo O fuel tree s = (tr, ONext s')).
Proof.
  intros wasm f a [_ Ht] tree Ht' uo bo O fuel s Hs. rewrite Ht in Ht'. injection Ht' as <-. split.
  - intros tr o E s' Hs'. exact (rot_ends uo bo O a (84 - a) fuel s tr o E Hs s' Hs').
  - intros Hf. exact (rot_halts uo bo O a (84 - a) s Hs fuel Hf).
Qed.

(* And what that memory is, field by field (`rot_words`), for the two offsets
   a module's function can have. *)
Theorem module_rot_words : forall wasm f a,
  module_rots wasm f a ->
  forall m t x,
  let X := slot t x in
  let y := word m (X + a) in
  let Y := slot t y in
  let c := word m (Y + (84 - a)) in
  let xo := word m (X + (84 - a)) in
  let yo := word m (Y + a) in
  let m' := rot_mem a (84 - a) m t x in
  X <> Y -> slot t c <> X -> slot t c <> Y -> slot t xo <> X -> slot t xo <> Y -> slot t yo <> Y ->
  word m' (Y + (84 - a)) = u32 x
  /\ word m' (X + a) = c
  /\ word m' (X + (84 - a)) = xo
  /\ word m' (Y + a) = yo
  /\ word m' (X + 48) = height_of m' t x
  /\ word m' (Y + 48) = height_of m' t y.
Proof.
  intros wasm f a [Ha _] m t x. apply rot_words. destruct Ha as [-> | ->]; [left | right]; split; reflexivity.
Qed.

(* Which of the listed functions of a module are one of the two routines,
   each with the offset of the child that comes up: the module's trees are
   made once, and each is compared with `rot_tree` of that offset. *)
Definition rots_all (wasm : list Z) (fs : list (Z * Z)) : list (Z * Z * bool) :=
  let MT := module_trees wasm in
  map (fun fa => (fst fa, snd fa,
                  ((snd fa =? 44) || (snd fa =? 40))
                  && match tab MT (fst fa) with
                     | Some t => tree_eqb t (rot_tree (snd fa) (84 - snd fa))
                     | None => false
                     end)) fs.

Theorem rots_all_sound : forall wasm fs f a,
  In (f, a, true) (rots_all wasm fs) -> module_rots wasm f a.
Proof.
  intros wasm fs f a H. unfold rots_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([f' a'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [Ea E]. split.
  - apply orb_true_iff in Ea. destruct Ea as [Ea | Ea]; apply Z.eqb_eq in Ea; [left | right]; exact Ea.
  - destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E].
    apply tree_eqb_eq in E. subst t.
    exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
Qed.

Print Assumptions module_rot_ends.
Print Assumptions module_rot_words.
Print Assumptions rots_all_sound.
