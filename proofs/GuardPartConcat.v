(* Probe, not a gate: the routine that joins two strings, its BODY proved on
   the reference run.

   As proofs/GuardPartPrint.v and proofs/GuardPartCopy.v: the routine is the
   tree GuardFunction.v's `module_tree` reads from a module's own bytes, and
   the theorem is about GuardWasmRef.v's `run` of that tree.

   The routine: `(a, b) -> r`. It reads the two lengths (the word four bytes
   into each block), asks one function for a block of their sum (all ones
   when the sum does not fit 32 bits), and copies `a`'s bytes and then `b`'s
   to the twelfth byte of what that function returned, each copy byte by
   byte under sixteen bytes and one `memory.copy` from sixteen on. It leaves
   what the function returned.

     `concat_tree c`  the tree, as the kernel reads it from a module; `c` is
                      the index of the function it calls (the one constant
                      that differs between modules)
     `concat_ends`    in EVERY run of it that ends in a state -- any fuel,
                      any answer of the call -- with `r` what the call left
                      and `m1` the memory the call left: when the result's
                      bytes and the two sources' lie in the address space
                      and the result's overlap neither source's, every byte
                      of the result past its twelfth is the byte `m1` held
                      in `a` and then in `b`, every other byte of memory is
                      as `m1` had it, and the one value left is `r`.

   What it does NOT say. That the run ends. What the called function is, what
   it returns, or what it does to memory: `r` and `m1` are whatever the call
   left (the lengths are read BEFORE the call, the bytes copied AFTER it).
   That the block at `r` has room for the bytes: the premise is about
   addresses only. Anything when a range ends at the very top of the address
   space. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy.
Import ListNotations.
Open Scope Z_scope.

Lemma u32_small : forall v, 0 <= v < M32 -> u32 v = v.
Proof. intros v H. unfold u32. apply Z.mod_small. exact H. Qed.

Lemma u32_range : forall v, 0 <= u32 v < M32.
Proof. intro v. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

Section Concat.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* ══ ONE COPY: THE BYTES AT LOCAL 6 TO LOCAL 5 ═════════════════════════ *)

Section Phase.

(* Where the copy's `if` stands in the body, and the local that holds how
   many bytes. *)
Variable p : nat.
Variable x : Z.

Definition segA : list (nat * plain) :=
  [((p + 2)%nat, QGet 6); ((p + 4)%nat, QGet x); ((p + 6)%nat, QBin 106); ((p + 7)%nat, QSet 7)].
Definition segL1 : list (nat * plain) :=
  [((p + 13)%nat, QGet 6); ((p + 15)%nat, QGet 7); ((p + 17)%nat, QBin 79)].
Definition segL2 : list (nat * plain) :=
  [((p + 20)%nat, QGet 5); ((p + 22)%nat, QGet 6); ((p + 24)%nat, QLoad 45 0); ((p + 27)%nat, QStore 58 0);
   ((p + 30)%nat, QGet 5); ((p + 32)%nat, QConst 1); ((p + 34)%nat, QBin 106); ((p + 35)%nat, QSet 5);
   ((p + 37)%nat, QGet 6); ((p + 39)%nat, QConst 1); ((p + 41)%nat, QBin 106); ((p + 42)%nat, QSet 6)].
Definition segM : list (nat * plain) :=
  [((p + 49)%nat, QGet 5); ((p + 51)%nat, QGet 6); ((p + 53)%nat, QGet x); ((p + 55)%nat, QCopy)].

Definition loop_body : list node :=
  plains_of segL1 ++ NBrIf (p + 18) 1 :: plains_of segL2 ++ [NBr (p + 44) 0].

Definition small : list node :=
  plains_of segA ++ [NBlock (p + 9) false [NLoop (p + 11) false loop_body]].

Definition phase : node := NIf p false true small (plains_of segM).

(* ── what the segments do to a state ── *)

Lemma segA_steps : forall loc mem glo ev,
  psteps uo bo segA (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 7 ((u32 (loc 6) + u32 (loc x)) mod M32)) [] mem glo ev).
Proof. reflexivity. Qed.

Lemma segL1_steps : forall loc mem glo ev,
  psteps uo bo segL1 (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (loc 6) <? u32 (loc 7) then 0 else 1] mem glo ev).
Proof. reflexivity. Qed.

Definition moved (loc : Z -> Z) (w : Z) : Z -> Z :=
  upd_loc (upd_loc loc 5 ((u32 (loc 5) + w) mod M32)) 6 ((u32 (loc 6) + w) mod M32).

Lemma segL2_steps : forall loc mem glo ev,
  psteps uo bo segL2 (mkC loc [] mem glo ev)
  = Some (mkC (moved loc 1) [] (mstore mem 1 (u32 (loc 5) + 0) (mle mem 1 (u32 (loc 6) + 0))) glo ev).
Proof. reflexivity. Qed.

Lemma segM_steps : forall loc mem glo ev,
  psteps uo bo segM (mkC loc [] mem glo ev)
  = Some (mkC loc [] (mcopy mem (u32 (loc 5)) (u32 (loc 6)) (u32 (loc x))) glo ev).
Proof. reflexivity. Qed.

(* ── the two ranges, and what has been copied so far ── *)

(* The memory and the locals the copy was entered with; the destination's
   address, the source's, and how many bytes. *)
Variable m0 : Z -> Z.
Variable l0 : Z -> Z.
Variable d0 s0 n : Z.
Hypothesis Hrange : 0 <= d0 /\ 0 <= s0 /\ 0 <= n /\ d0 + n <= M32 /\ s0 + n < M32.
Hypothesis Hapart : d0 + n <= s0 \/ s0 + n <= d0.

(* The copy writes locals 5, 6 and 7 and no other. *)
Definition same_but (loc : Z -> Z) : Prop := forall i, i <> 5 -> i <> 6 -> i <> 7 -> loc i = l0 i.

Definition CS (k : Z) (loc mem : Z -> Z) : Prop :=
  0 <= k <= n /\ u32 (loc 7) = s0 + n /\ u32 (loc 6) = s0 + k /\ u32 (loc 5) = (d0 + k) mod M32
  /\ (forall y, d0 <= y < d0 + k -> mbyte mem y = mbyte m0 (s0 + (y - d0)))
  /\ (forall y, ~ (d0 <= y < d0 + k) -> mem y = m0 y)
  /\ same_but loc.

Lemma cs_step : forall k loc mem (w : nat),
  CS k loc mem -> (0 < w)%nat -> k + Z.of_nat w <= n ->
  CS (k + Z.of_nat w) (moved loc (Z.of_nat w))
     (mstore mem (Z.of_nat w) (u32 (loc 5) + 0) (mle mem w (u32 (loc 6) + 0))).
Proof.
  intros k loc mem w (Hk & H7 & H6 & H5 & Hc & Ho & Hsame) Hw Hle.
  assert (E5 : u32 (loc 5) = d0 + k) by (rewrite H5; apply Z.mod_small; unfold M32 in *; lia).
  unfold CS, same_but, moved, upd_loc. cbv beta.
  change (6 =? 7) with false. change (5 =? 7) with false. change (6 =? 6) with true.
  change (6 =? 5) with false. change (5 =? 5) with true. cbv iota.
  rewrite E5, H6, !Z.add_0_r.
  split; [lia |]. split; [exact H7 |].
  split; [unfold u32; rewrite Z.mod_mod by (unfold M32; lia);
          rewrite Z.mod_small by (unfold M32 in *; lia); lia |].
  split; [unfold u32; rewrite Z.mod_mod by (unfold M32; lia); f_equal; lia |].
  split; [| split].
  - intros y Hy. destruct (Z.lt_ge_cases y (d0 + k)) as [Hlt | Hge].
    + unfold mbyte. rewrite stored_out by lia. exact (Hc y ltac:(lia)).
    + rewrite copied_bytes by lia.
      replace (s0 + k + (y - (d0 + k))) with (s0 + (y - d0)) by lia.
      unfold mbyte. rewrite (Ho (s0 + (y - d0))) by lia. reflexivity.
  - intros y Hy. rewrite stored_out by lia. apply Ho. lia.
  - intros i Hi5 Hi6 Hi7.
    destruct (Z.eqb_spec 6 i) as [Hq | _]; [exfalso; apply Hi6; symmetry; exact Hq |].
    destruct (Z.eqb_spec 5 i) as [Hq | _]; [exfalso; apply Hi5; symmetry; exact Hq |].
    exact (Hsame i Hi5 Hi6 Hi7).
Qed.

Lemma cs_good : forall loc mem, CS n loc mem -> good m0 d0 s0 n mem.
Proof.
  intros loc mem (_ & _ & _ & _ & Hc & Ho & _). split; [| exact Ho].
  intros i Hi. rewrite (Hc (d0 + i)) by lia. f_equal. lia.
Qed.

Lemma cs_same : forall k loc mem, CS k loc mem -> same_but loc.
Proof. intros k loc mem (_ & _ & _ & _ & _ & _ & H). exact H. Qed.

(* ── the loop that copies byte by byte ── *)

Definition bpost (k : Z) (ob : outcome) : Prop :=
  match ob with
  | OBr 0%nat s' => CS (k + 1) (cloc s') (cmem s')
  | OBr 1%nat s' => CS n (cloc s') (cmem s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma body_ok : forall f loc mem glo ev t ob k,
  run uo bo O f loop_body (mkC loc [] mem glo ev) = (t, ob) -> CS k loc mem -> bpost k ob.
Proof.
  intros f loc mem glo ev t ob k E HC. unfold loop_body in E.
  destruct (seg_end uo bo O segL1 _ f _ t ob E) as [[-> | ->] | (s1 & f1 & t1 & Hp & Hr)]; try exact I.
  rewrite segL1_steps in Hp. injection Hp as <-.
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
  cbn [run node_run cstk] in Hr.
  pose proof HC as (Hk & H7 & H6 & H5 & Hc & Ho & Hsame).
  destruct (u32 (loc 6) <? u32 (loc 7)) eqn:Elt.
  - (* bytes are left *)
    change (u32 0 =? 0) with true in Hr. cbv iota in Hr. rewrite with_stk_mk in Hr.
    destruct (run uo bo O f1 _ _) as [t2 o2] eqn:E2 in Hr. injection Hr as _ <-.
    apply Z.ltb_lt in Elt. rewrite H6, H7 in Elt.
    destruct (seg_end uo bo O segL2 _ f1 _ t2 o2 E2) as [[-> | ->] | (s2 & f2 & t3 & Hp & Hr)]; try exact I.
    rewrite segL2_steps in Hp. injection Hp as <-.
    destruct f2 as [|f2]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
    cbn [run node_run] in Hr. injection Hr as _ <-.
    cbn [bpost cloc cmem]. exact (cs_step k loc mem 1 HC ltac:(lia) ltac:(lia)).
  - (* none is left *)
    change (u32 1 =? 0) with false in Hr. cbv iota in Hr. injection Hr as _ <-.
    apply Z.ltb_ge in Elt. rewrite H6, H7 in Elt.
    cbn [bpost with_stk cloc cmem]. replace n with k by lia. exact HC.
Qed.

(* The loop is left by its branch to the block around it, and by no other
   way that ends in a state. *)
Definition lpost (o : outcome) : Prop :=
  match o with
  | OBr 0%nat s' => CS n (cloc s') (cmem s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma loop_ok : forall f loc mem glo ev tr o k,
  run uo bo O f [NLoop (p + 11) false loop_body] (mkC loc [] mem glo ev) = (tr, o) -> CS k loc mem -> lpost o.
Proof.
  induction f as [|f IH]; intros loc mem glo ev tr o k E HC.
  - cbn [run] in E. injection E as _ <-. exact I.
  - destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn & Ho). clear E.
    cbn [node_run cstk] in Hn. rewrite with_stk_mk in Hn.
    destruct (run uo bo O f loop_body _) as [t ob] eqn:Eb in Hn.
    pose proof (body_ok f loc mem glo ev t ob k Eb HC) as Hb.
    destruct ob as [s1 | [|[|l]] s1 | s1 | |]; cbn [bpost] in Hb; try contradiction.
    + (* a branch to the loop *)
      destruct s1 as [loc1 stk1 mem1 glo1 ev1]. rewrite with_stk_mk in Hn.
      destruct (run uo bo O f [NLoop (p + 11) false loop_body] _) as [t' o'] eqn:E' in Hn. injection Hn as _ <-.
      cbn [cloc cmem] in Hb. pose proof (IH loc1 mem1 glo1 ev1 t' o' (k + 1) E' Hb) as Hl.
      destruct Ho as [-> | (s' & -> & _)]; [exact Hl | exact (False_ind _ Hl)].
    + (* a branch out, to the block *)
      cbn [leave] in Hn. injection Hn as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [| discriminate Ex].
      cbn [lpost]. exact Hb.
    + cbn [leave] in Hn. injection Hn as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
    + cbn [leave] in Hn. injection Hn as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
Qed.

(* The block around the loop ends at its end, every byte copied. *)
Definition blpost (o : outcome) : Prop :=
  match o with
  | ONext s' => cstk s' = [] /\ CS n (cloc s') (cmem s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma block_ok : forall f loc mem glo ev tr o k,
  run uo bo O f [NBlock (p + 9) false [NLoop (p + 11) false loop_body]] (mkC loc [] mem glo ev) = (tr, o) ->
  CS k loc mem -> blpost o.
Proof.
  intros f loc mem glo ev tr o k E HC.
  destruct f as [|f]; [cbn [run] in E; injection E as _ <-; exact I |].
  destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn & Ho). clear E.
  cbn [node_run cstk] in Hn. rewrite with_stk_mk in Hn.
  destruct (run uo bo O f [NLoop (p + 11) false loop_body] _) as [t ol] eqn:El in Hn. injection Hn as _ <-.
  pose proof (loop_ok f loc mem glo ev t ol k El HC) as Hl.
  destruct ol as [s1 | [|l] s1 | s1 | |]; cbn [lpost] in Hl; try contradiction.
  - destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cloc cmem] in Hl.
    cbn [leave] in Ho. unfold leave_at in Ho. cbn [arity Nat.leb cstk firstn app] in Ho.
    rewrite with_stk_mk in Ho.
    destruct Ho as [-> | (s' & Ex & [-> | ->])].
    + cbn [blpost cstk cloc cmem]. split; [reflexivity | exact Hl].
    + injection Ex as <-. cbn [blpost cstk cloc cmem]. split; [reflexivity | exact Hl].
    + exact I.
  - cbn [leave] in Ho. destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
  - cbn [leave] in Ho. destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
Qed.

(* The copy, entered on its test's value: it ends at its end with the bytes
   copied, the stack empty and every local but 5, 6 and 7 as it was -- or it
   does not end in a state. *)
Lemma phase_ok : forall f rest c glo ev tr o,
  run uo bo O (S f) (phase :: rest) (mkC l0 [c] m0 glo ev) = (tr, o) ->
  c = (if n <? 16 then 1 else 0) ->
  u32 (l0 5) = d0 -> u32 (l0 6) = s0 -> u32 (l0 x) = n ->
  (o = OFuel \/ o = OTrap)
  \/ exists s1 t2, cstk s1 = [] /\ good m0 d0 s0 n (cmem s1) /\ same_but (cloc s1)
                   /\ run uo bo O f rest s1 = (t2, o).
Proof.
  intros f rest c glo ev tr o E Hc H5 H6 Hx. subst c.
  unfold phase in E. apply (run_if uo bo O) in E. destruct E as (tb & ob & Eb & Hrest).
  destruct (n <? 16) eqn:E16.
  - (* under sixteen: byte by byte *)
    change (u32 1 =? 0) with false in Eb. cbv iota in Eb. unfold small in Eb.
    destruct (seg_end uo bo O segA _ f _ tb ob Eb) as [[-> | ->] | (sA & fA & tA & Hp & Hr)].
    + cbn [leave] in Hrest. left. left. exact Hrest.
    + cbn [leave] in Hrest. left. right. exact Hrest.
    + rewrite segA_steps in Hp. injection Hp as <-.
      set (locA := upd_loc l0 7 ((u32 (l0 6) + u32 (l0 x)) mod M32)) in *.
      assert (CA : CS 0 locA m0).
      { pose proof (u32_range (l0 5)) as B5. rewrite H5 in B5.
        unfold CS, same_but, locA, upd_loc. change (7 =? 7) with true. change (7 =? 6) with false.
        change (7 =? 5) with false. cbv iota. rewrite H5, H6, Hx.
        split; [lia |].
        split; [unfold u32; rewrite Z.mod_mod by (unfold M32; lia); apply Z.mod_small; unfold M32 in *; lia |].
        split; [lia |].
        split; [rewrite Z.add_0_r; symmetry; apply Z.mod_small; unfold M32 in *; lia |].
        split; [intros y Hy; lia |]. split; [intros y _; reflexivity |].
        intros i _ _ Hi7. destruct (Z.eqb_spec 7 i) as [Hq | _]; [exfalso; apply Hi7; symmetry; exact Hq | reflexivity]. }
      pose proof (block_ok fA locA m0 glo ev tA ob 0 Hr CA) as Hb.
      destruct ob as [s1 | l s1 | s1 | |]; cbn [blpost] in Hb; try contradiction.
      * destruct Hb as (Hstk & HC). destruct s1 as [loc1 stk1 mem1 glo1 ev1].
        cbn [cstk cloc cmem] in Hstk, HC. subst stk1.
        cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
        rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
        right. exists (mkC loc1 [] mem1 glo1 ev1), t2. cbn [cstk cloc cmem].
        split; [reflexivity |]. split; [exact (cs_good loc1 mem1 HC) |].
        split; [exact (cs_same n loc1 mem1 HC) | exact E2].
      * cbn [leave] in Hrest. left. right. exact Hrest.
      * cbn [leave] in Hrest. left. left. exact Hrest.
  - (* sixteen or more: one memory.copy *)
    change (u32 0 =? 0) with true in Eb. cbv iota in Eb.
    destruct (plains_end uo bo O segM f _ tb ob Eb) as [[-> | ->] | (sE & Hp & ->)].
    + cbn [leave] in Hrest. left. left. exact Hrest.
    + cbn [leave] in Hrest. left. right. exact Hrest.
    + rewrite segM_steps in Hp. injection Hp as <-.
      cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
      rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
      right. eexists _, t2. split; [| split; [| split; [| exact E2]]]; cbn [cstk cloc cmem].
      * reflexivity.
      * rewrite H5, H6, Hx. unfold good, mbyte, mcopy. split.
        -- intros i Hi.
           replace ((d0 <=? d0 + i) && (d0 + i <? d0 + n)) with true
             by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
           replace (s0 + (d0 + i - d0)) with (s0 + i) by lia. reflexivity.
        -- intros a Ha.
           replace ((d0 <=? a) && (a <? d0 + n)) with false; [reflexivity |].
           symmetry. apply andb_false_iff.
           destruct (Z.leb_spec d0 a) as [H | H]; [right; apply Z.ltb_ge; lia | left; reflexivity].
      * intros i _ _ _. reflexivity.
Qed.

End Phase.

(* ══ THE ROUTINE ═══════════════════════════════════════════════════════ *)

(* The index of the function the routine calls for the result's block. *)
Variable c : Z.

Definition segH : list (nat * plain) :=
  [(0%nat, QGet 0); (2%nat, QLoad 40 4); (5%nat, QSet 2); (7%nat, QGet 1); (9%nat, QLoad 40 4);
   (12%nat, QSet 3); (14%nat, QGet 2); (16%nat, QGet 3); (18%nat, QBin 106); (19%nat, QSet 7);
   (21%nat, QConst 4294967295); (23%nat, QGet 7); (25%nat, QGet 7); (27%nat, QGet 2); (29%nat, QBin 73);
   (30%nat, QSelect); (31%nat, QSet 7); (33%nat, QGet 7)].
Definition segP1 : list (nat * plain) :=
  [(37%nat, QSet 4); (39%nat, QGet 4); (41%nat, QConst 12); (43%nat, QBin 106); (44%nat, QSet 5);
   (46%nat, QGet 0); (48%nat, QConst 12); (50%nat, QBin 106); (51%nat, QSet 6);
   (53%nat, QGet 2); (55%nat, QConst 16); (57%nat, QBin 73)].
Definition segP2 : list (nat * plain) :=
  [(118%nat, QGet 4); (120%nat, QConst 12); (122%nat, QBin 106); (123%nat, QGet 2); (125%nat, QBin 106);
   (126%nat, QSet 5); (128%nat, QGet 1); (130%nat, QConst 12); (132%nat, QBin 106); (133%nat, QSet 6);
   (135%nat, QGet 3); (137%nat, QConst 16); (139%nat, QBin 73)].
Definition segE : list (nat * plain) := [(200%nat, QGet 4)].

Definition concat_tree : list node :=
  plains_of segH ++ NCall 35 c 1 1 :: plains_of segP1 ++ phase 58 2 :: plains_of segP2
    ++ phase 140 3 :: plains_of segE.

(* The two lengths, as the routine reads them, and what it asks a block for. *)
Definition len_a (loc mem : Z -> Z) : Z := mload mem 40 (u32 (loc 0) + 4).
Definition len_b (loc mem : Z -> Z) : Z := mload mem 40 (u32 (loc 1) + 4).
Definition asked (loc mem : Z -> Z) : Z :=
  let t := (u32 (len_a loc mem) + u32 (len_b loc mem)) mod M32 in
  if u32 (if u32 t <? u32 (len_a loc mem) then 1 else 0) =? 0 then t else 4294967295.
Definition locH (loc mem : Z -> Z) : Z -> Z :=
  upd_loc (upd_loc (upd_loc (upd_loc loc 2 (len_a loc mem)) 3 (len_b loc mem)) 7
             ((u32 (len_a loc mem) + u32 (len_b loc mem)) mod M32)) 7 (asked loc mem).

Lemma segH_steps : forall loc mem glo ev,
  psteps uo bo segH (mkC loc [] mem glo ev) = Some (mkC (locH loc mem) [asked loc mem] mem glo ev).
Proof. reflexivity. Qed.

Definition locP1 (loc : Z -> Z) (r : Z) : Z -> Z :=
  upd_loc (upd_loc (upd_loc loc 4 r) 5 ((u32 r + 12) mod M32)) 6 ((u32 (loc 0) + 12) mod M32).

Lemma segP1_steps : forall loc r mem glo ev,
  psteps uo bo segP1 (mkC loc [r] mem glo ev)
  = Some (mkC (locP1 loc r) [if u32 (loc 2) <? 16 then 1 else 0] mem glo ev).
Proof. reflexivity. Qed.

Definition locP2 (loc : Z -> Z) : Z -> Z :=
  upd_loc (upd_loc loc 5 ((u32 ((u32 (loc 4) + 12) mod M32) + u32 (loc 2)) mod M32)) 6
          ((u32 (loc 1) + 12) mod M32).

Lemma segP2_steps : forall loc mem glo ev,
  psteps uo bo segP2 (mkC loc [] mem glo ev)
  = Some (mkC (locP2 loc) [if u32 (loc 3) <? 16 then 1 else 0] mem glo ev).
Proof. reflexivity. Qed.

Lemma segE_steps : forall loc mem glo ev,
  psteps uo bo segE (mkC loc [] mem glo ev) = Some (mkC loc [loc 4] mem glo ev).
Proof. reflexivity. Qed.

(* The call: one operand taken, one value left, and memory, the globals and
   the count of calls as the call left them. *)
Lemma run_call : forall f pos rest loc v mem glo ev tr o,
  run uo bo O (S f) (NCall pos c 1 1 :: rest) (mkC loc [v] mem glo ev) = (tr, o) ->
  exists t2, run uo bo O f rest (mkC loc [oval O ev 0] (omem O ev) (oglo O ev) (S ev)) = (t2, o).
Proof.
  intros f pos rest loc v mem glo ev tr o E.
  cbn [run node_run cstk cloc cmem cglo cev length Nat.leb] in E.
  unfold results in E. cbn [seq map skipn app] in E.
  destruct (run uo bo O f rest _) as [t2 o2] eqn:E2 in E. injection E as _ <-. exists t2. exact E2.
Qed.

(* What is said of the memory a run ends with: `la` bytes of `a` and then
   `lb` bytes of `b`, as `m1` held them, past the twelfth byte of `r`; every
   other byte as `m1` had it. *)
Definition joined (m1 : Z -> Z) (r a b la lb : Z) (mem : Z -> Z) : Prop :=
  (forall i, 0 <= i < la -> mbyte mem (r + 12 + i) = mbyte m1 (a + 12 + i))
  /\ (forall i, 0 <= i < lb -> mbyte mem (r + 12 + la + i) = mbyte m1 (b + 12 + i))
  /\ (forall y, ~ (r + 12 <= y < r + 12 + la + lb) -> mem y = m1 y).

Theorem concat_ends : forall f s tr o,
  run uo bo O f concat_tree s = (tr, o) ->
  cstk s = [] ->
  forall a b la lb r,
    a = u32 (cloc s 0) -> b = u32 (cloc s 1) ->
    la = u32 (len_a (cloc s) (cmem s)) -> lb = u32 (len_b (cloc s) (cmem s)) ->
    r = u32 (oval O (cev s) 0) ->
    a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 ->
    (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r + 12) ->
    (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r + 12) ->
    forall s', outst o s' ->
      joined (omem O (cev s)) r a b la lb (cmem s') /\ cstk s' = [oval O (cev s) 0] /\ o = ONext s'.
Proof.
  intros f [loc stk mem glo ev] tr o E Hs a b la lb r Ea Eb Ela Elb Er Ha Hb Hr HapA HapB s' Hs'.
  cbn [cstk cloc cmem cev] in *. subst stk.
  pose proof (u32_range (loc 0)) as Ba. pose proof (u32_range (loc 1)) as Bb.
  pose proof (u32_range (len_a loc mem)) as Bla. pose proof (u32_range (len_b loc mem)) as Blb.
  pose proof (u32_range (oval O ev 0)) as Br.
  rewrite <- Ea in Ba. rewrite <- Eb in Bb. rewrite <- Ela in Bla. rewrite <- Elb in Blb. rewrite <- Er in Br.
  unfold concat_tree in E.
  (* the two lengths and the size asked *)
  destruct (seg_end uo bo O segH _ f _ tr o E) as [[-> | ->] | (sH & fH & tH & Hp & E1)]; try (destruct Hs').
  rewrite segH_steps in Hp. injection Hp as <-.
  (* the call *)
  destruct fH as [|fH]; [cbn [run] in E1; injection E1 as _ <-; destruct Hs' |].
  apply run_call in E1. destruct E1 as (t1 & E1).
  set (rv := oval O ev 0) in *. set (m1 := omem O ev) in *.
  (* the first copy's addresses *)
  destruct (seg_end uo bo O segP1 _ fH _ t1 o E1) as [[-> | ->] | (sP & fP & tP & Hp & E2)]; try (destruct Hs').
  rewrite segP1_steps in Hp. injection Hp as <-.
  destruct fP as [|fP]; [cbn [run] in E2; injection E2 as _ <-; destruct Hs' |].
  set (l1 := locP1 (locH loc mem) rv) in *.
  assert (L10 : l1 0 = loc 0) by reflexivity.
  assert (L11 : l1 1 = loc 1) by reflexivity.
  assert (L12 : l1 2 = len_a loc mem) by reflexivity.
  assert (L13 : l1 3 = len_b loc mem) by reflexivity.
  assert (L14 : l1 4 = rv) by reflexivity.
  assert (L15 : u32 (l1 5) = r + 12).
  { change (l1 5) with ((u32 rv + 12) mod M32). rewrite <- Er.
    rewrite (Z.mod_small (r + 12)) by lia. apply u32_small. lia. }
  assert (L16 : u32 (l1 6) = a + 12).
  { change (l1 6) with ((u32 (loc 0) + 12) mod M32). rewrite <- Ea.
    rewrite (Z.mod_small (a + 12)) by lia. apply u32_small. lia. }
  assert (L12' : u32 (l1 2) = la) by (rewrite L12; symmetry; exact Ela).
  change (locH loc mem 2) with (len_a loc mem) in E2. rewrite <- Ela in E2.
  destruct (phase_ok 58 2 m1 l1 (r + 12) (a + 12) la ltac:(lia) ltac:(lia) fP _ _ _ _ tP o E2 eq_refl L15 L16 L12')
    as [[-> | ->] | (s1 & t2 & Hstk1 & G1 & S1 & E3)]; try (destruct Hs').
  destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cstk cloc cmem] in Hstk1, G1, S1. subst stk1.
  (* the second copy's addresses *)
  destruct (seg_end uo bo O segP2 _ fP _ t2 o E3) as [[-> | ->] | (sQ & fQ & tQ & Hp & E4)]; try (destruct Hs').
  rewrite segP2_steps in Hp. injection Hp as <-.
  destruct fQ as [|fQ]; [cbn [run] in E4; injection E4 as _ <-; destruct Hs' |].
  pose proof (S1 1 ltac:(lia) ltac:(lia) ltac:(lia)) as K1. rewrite L11 in K1.
  pose proof (S1 2 ltac:(lia) ltac:(lia) ltac:(lia)) as K2. rewrite L12 in K2.
  pose proof (S1 3 ltac:(lia) ltac:(lia) ltac:(lia)) as K3. rewrite L13 in K3.
  pose proof (S1 4 ltac:(lia) ltac:(lia) ltac:(lia)) as K4. rewrite L14 in K4.
  set (l2 := locP2 loc1) in *.
  assert (L24 : l2 4 = rv) by (rewrite <- K4; reflexivity).
  assert (L25 : u32 (l2 5) = r + 12 + la).
  { change (l2 5) with ((u32 ((u32 (loc1 4) + 12) mod M32) + u32 (loc1 2)) mod M32).
    rewrite K4, K2, <- Er, <- Ela.
    rewrite (u32_small ((r + 12) mod M32)) by (rewrite Z.mod_small; lia).
    rewrite (Z.mod_small (r + 12)) by lia. rewrite (Z.mod_small (r + 12 + la)) by lia. apply u32_small. lia. }
  assert (L26 : u32 (l2 6) = b + 12).
  { change (l2 6) with ((u32 (loc1 1) + 12) mod M32). rewrite K1, <- Eb.
    rewrite (Z.mod_small (b + 12)) by lia. apply u32_small. lia. }
  assert (L23 : u32 (l2 3) = lb).
  { change (l2 3) with (loc1 3). rewrite K3. symmetry. exact Elb. }
  rewrite K3, <- Elb in E4.
  destruct (phase_ok 140 3 mem1 l2 (r + 12 + la) (b + 12) lb ltac:(lia) ltac:(lia) fQ _ _ _ _ tQ o E4 eq_refl
              L25 L26 L23) as [[-> | ->] | (s2 & t3 & Hstk2 & G2 & S2 & E5)]; try (destruct Hs').
  destruct s2 as [loc2 stk2 mem2 glo2 ev2]. cbn [cstk cloc cmem] in Hstk2, G2, S2. subst stk2.
  (* the value left *)
  destruct (plains_end uo bo O segE fQ _ t3 o E5) as [[-> | ->] | (sE & Hp & ->)];
    [destruct Hs' | destruct Hs' |].
  rewrite segE_steps in Hp. injection Hp as <-. cbn [outst] in Hs'. subst s'. cbn [cmem cstk].
  pose proof (S2 4 ltac:(lia) ltac:(lia) ltac:(lia)) as K24. rewrite L24 in K24.
  split; [| split; [rewrite K24; reflexivity | reflexivity]].
  destruct G1 as (G1c & G1o). destruct G2 as (G2c & G2o).
  split; [| split].
  - intros i Hi. unfold mbyte. rewrite (G2o (r + 12 + i)) by lia. exact (G1c i Hi).
  - intros i Hi. rewrite (G2c i Hi). unfold mbyte. rewrite (G1o (b + 12 + i)) by lia. reflexivity.
  - intros y Hy. rewrite (G2o y) by lia. apply G1o. lia.
Qed.

End Concat.

Print Assumptions concat_ends.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine, calling function `c`: the tree
   the kernel reads from the module's own bytes for that index is
   `concat_tree c`. *)
Definition module_concats (wasm : list Z) (f c : Z) : Prop := module_tree wasm f = Some (concat_tree c).

Theorem module_concat_ends : forall wasm f c,
  module_concats wasm f c ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    cstk s = [] ->
    let a := u32 (cloc s 0) in
    let b := u32 (cloc s 1) in
    let la := u32 (len_a (cloc s) (cmem s)) in
    let lb := u32 (len_b (cloc s) (cmem s)) in
    let r := u32 (oval O (cev s) 0) in
    a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 ->
    (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r + 12) ->
    (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r + 12) ->
    forall s', outst o s' ->
      joined (omem O (cev s)) r a b la lb (cmem s') /\ cstk s' = [oval O (cev s) 0] /\ o = ONext s'.
Proof.
  intros wasm f c Ht tree Ht' uo bo O fuel s tr o E Hs a b la lb r Ha Hb Hr HapA HapB s' Hs'.
  unfold module_concats in Ht. rewrite Ht in Ht'. injection Ht' as <-.
  exact (concat_ends uo bo O c fuel s tr o E Hs a b la lb r eq_refl eq_refl eq_refl eq_refl eq_refl
           Ha Hb Hr HapA HapB s' Hs').
Qed.

(* Which of the listed functions of a module are the routine, each with the
   function it is to call: the module's trees are made once, and each is
   compared with `concat_tree` of that index. *)
Definition concats_all (wasm : list Z) (fs : list (Z * Z)) : list (Z * Z * bool) :=
  let MT := module_trees wasm in
  map (fun fc => (fst fc, snd fc,
                  match tab MT (fst fc) with Some t => tree_eqb t (concat_tree (snd fc)) | None => false end)) fs.

Theorem concats_all_sound : forall wasm fs f c,
  In (f, c, true) (concats_all wasm fs) -> module_concats wasm f c.
Proof.
  intros wasm fs f c H. unfold concats_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([f' c'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E].
  apply tree_eqb_eq in E. subst t.
  exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
Qed.

Print Assumptions module_concat_ends.
Print Assumptions concats_all_sound.
