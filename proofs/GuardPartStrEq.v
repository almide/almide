(* Probe, not a gate: the routine that says whether two strings are equal, its
   BODY proved on the reference run.

   As proofs/GuardPartPrint.v, GuardPartCopy.v and GuardPartConcat.v: the
   routine is the tree GuardFunction.v's `module_tree` reads from a module's
   own bytes, and the theorem is about GuardWasmRef.v's `run` of that tree.

   The routine: `(a, b) -> 0 | 1`. The same address: 1. Two lengths (the word
   four bytes into each block) that differ: 0. Else it compares the bytes past
   the twelfth of each, eight at a time while eight are left and then one by
   one, and returns 0 at the first that differ and 1 at the end.

     `streq_tree x`  the tree, as the kernel reads it from a module; `x` is
                     the index of the function called on the path after the
                     last loop, which no run takes
     `streq_ends`    in EVERY run of it that ends in a state -- any fuel --
                     when the two strings' bytes lie in the address space:
                     the run ends in a `return`; memory is as it was; the one
                     value left is 1 when the lengths are the same and every
                     byte of the one is the byte of the other at the same
                     place, and 0 when not.

   What it does NOT say. That the run ends. That the two words are lengths, or
   that the bytes are inside the blocks: the premise is about addresses only. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat.
Import ListNotations.
Open Scope Z_scope.

(* ══ NUMBERS READ FROM MEMORY, COMPARED ════════════════════════════════ *)

Lemma mle_bound : forall m n a, 0 <= mle m n a < 256 ^ Z.of_nat n.
Proof.
  intros m n. induction n as [|n IH]; intro a.
  - cbn [mle]. change (256 ^ Z.of_nat 0) with 1. lia.
  - cbn [mle]. pose proof (mbyte_range m a) as Hb. pose proof (IH (a + 1)) as Hr.
    rewrite Nat2Z.inj_succ, Z.pow_succ_r by lia. nia.
Qed.

(* The same bytes read as the same number. *)
Lemma mle_same : forall m n a b,
  (forall i, (i < n)%nat -> mbyte m (a + Z.of_nat i) = mbyte m (b + Z.of_nat i)) -> mle m n a = mle m n b.
Proof.
  intros m n. induction n as [|n IH]; intros a b H; [reflexivity |].
  cbn [mle]. rewrite (IH (a + 1) (b + 1)).
  - pose proof (H 0%nat ltac:(lia)) as H0. change (Z.of_nat 0) with 0 in H0. rewrite !Z.add_0_r in H0.
    rewrite H0. reflexivity.
  - intros i Hi. pose proof (H (S i) ltac:(lia)) as Hs. rewrite Nat2Z.inj_succ in Hs.
    replace (a + 1 + Z.of_nat i) with (a + Z.succ (Z.of_nat i)) by lia.
    replace (b + 1 + Z.of_nat i) with (b + Z.succ (Z.of_nat i)) by lia. exact Hs.
Qed.

Lemma mle1 : forall m a, mle m 1 a = mbyte m a.
Proof. intros m a. cbn [mle]. lia. Qed.

(* The state a segment came to, put in its place AS IT IS WRITTEN (`injection`
   would unfold the numbers read from memory). *)
Lemma some_inj : forall (A : Type) (u v : A), Some u = Some v -> u = v.
Proof. intros A u v H. injection H as H. exact H. Qed.

Ltac got Hp := apply some_inj in Hp; match type of Hp with _ = ?s => subst s end.

Section StrEq.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The function called on the path after the last loop. *)
Variable x : Z.

(* `return v`. *)
Definition ret (p : nat) (v : Z) : list node := [NPlain p (QConst v); NReturn (p + 2)].

Definition segH : list (nat * plain) := [(0%nat, QGet 0); (2%nat, QGet 1); (4%nat, QBin 70)].
Definition segB : list (nat * plain) :=
  [(11%nat, QGet 0); (13%nat, QLoad 40 4); (16%nat, QSet 2); (18%nat, QGet 2); (20%nat, QGet 1);
   (22%nat, QLoad 40 4); (25%nat, QBin 71)].
Definition segC : list (nat * plain) := [(32%nat, QConst 0); (34%nat, QSet 3)].
Definition seg8a : list (nat * plain) :=
  [(40%nat, QGet 3); (42%nat, QConst 8); (44%nat, QBin 106); (45%nat, QGet 2); (47%nat, QBin 75)].
Definition seg8b : list (nat * plain) :=
  [(50%nat, QGet 0); (52%nat, QGet 3); (54%nat, QBin 106); (55%nat, QLoad 41 12);
   (58%nat, QGet 1); (60%nat, QGet 3); (62%nat, QBin 106); (63%nat, QLoad 41 12); (66%nat, QBin 82)].
Definition seg8c : list (nat * plain) :=
  [(73%nat, QGet 3); (75%nat, QConst 8); (77%nat, QBin 106); (78%nat, QSet 3)].
Definition seg1a : list (nat * plain) := [(86%nat, QGet 3); (88%nat, QGet 2); (90%nat, QBin 79)].
Definition seg1b : list (nat * plain) :=
  [(97%nat, QGet 0); (99%nat, QGet 3); (101%nat, QBin 106); (102%nat, QLoad 45 12);
   (105%nat, QGet 1); (107%nat, QGet 3); (109%nat, QBin 106); (110%nat, QLoad 45 12); (113%nat, QBin 71)].
Definition seg1c : list (nat * plain) :=
  [(120%nat, QGet 3); (122%nat, QConst 1); (124%nat, QBin 106); (125%nat, QSet 3)].

Definition body8 : list node :=
  plains_of seg8a ++ NBrIf 48 1 :: plains_of seg8b ++ NIf 67 false false (ret 69 0) []
    :: plains_of seg8c ++ [NBr 80 0].
Definition body1 : list node :=
  plains_of seg1a ++ NIf 91 false false (ret 93 1) [] :: plains_of seg1b
    ++ NIf 114 false false (ret 116 0) [] :: plains_of seg1c ++ [NBr 127 0].
Definition tail : list node := [NPlain 130 (QConst 1); NCall 132 x 1 0; NUnreachable 134].

Definition streq_tree : list node :=
  plains_of segH ++ NIf 5 false false (ret 7 1) [] :: plains_of segB ++ NIf 26 false false (ret 28 0) []
    :: plains_of segC ++ NBlock 36 false [NLoop 38 false body8] :: NLoop 84 false body1 :: tail.

(* ── what the segments do to a state ── *)

Lemma segH_steps : forall loc mem glo ev,
  psteps uo bo segH (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (loc 0) =? u32 (loc 1) then 1 else 0] mem glo ev).
Proof. reflexivity. Qed.

Lemma segB_steps : forall loc mem glo ev,
  psteps uo bo segB (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 2 (mload mem 40 (u32 (loc 0) + 4)))
              [if u32 (mload mem 40 (u32 (loc 0) + 4)) =? u32 (mload mem 40 (u32 (loc 1) + 4)) then 0 else 1]
              mem glo ev).
Proof. reflexivity. Qed.

Lemma segC_steps : forall loc mem glo ev,
  psteps uo bo segC (mkC loc [] mem glo ev) = Some (mkC (upd_loc loc 3 0) [] mem glo ev).
Proof. reflexivity. Qed.

Lemma seg8a_steps : forall loc mem glo ev,
  psteps uo bo seg8a (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (loc 2) <? u32 ((u32 (loc 3) + 8) mod M32) then 1 else 0] mem glo ev).
Proof. reflexivity. Qed.

Lemma seg8b_steps : forall loc mem glo ev,
  psteps uo bo seg8b (mkC loc [] mem glo ev)
  = Some (mkC loc [if u64 (mle mem 8 (u32 ((u32 (loc 0) + u32 (loc 3)) mod M32) + 12))
                      =? u64 (mle mem 8 (u32 ((u32 (loc 1) + u32 (loc 3)) mod M32) + 12)) then 0 else 1]
              mem glo ev).
Proof. reflexivity. Qed.

Lemma seg8c_steps : forall loc mem glo ev,
  psteps uo bo seg8c (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 3 ((u32 (loc 3) + 8) mod M32)) [] mem glo ev).
Proof. reflexivity. Qed.

Lemma seg1a_steps : forall loc mem glo ev,
  psteps uo bo seg1a (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (loc 3) <? u32 (loc 2) then 0 else 1] mem glo ev).
Proof. reflexivity. Qed.

Lemma seg1b_steps : forall loc mem glo ev,
  psteps uo bo seg1b (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (mle mem 1 (u32 ((u32 (loc 0) + u32 (loc 3)) mod M32) + 12))
                      =? u32 (mle mem 1 (u32 ((u32 (loc 1) + u32 (loc 3)) mod M32) + 12)) then 0 else 1]
              mem glo ev).
Proof. reflexivity. Qed.

Lemma seg1c_steps : forall loc mem glo ev,
  psteps uo bo seg1c (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 3 ((u32 (loc 3) + 1) mod M32)) [] mem glo ev).
Proof. reflexivity. Qed.

(* ── how a list goes on after its first instruction ── *)

Lemma run_cons : forall f n r s tr o,
  run uo bo O (S f) (n :: r) s = (tr, o) ->
  exists t1 o1, node_run uo bo O (run uo bo O f) n s = (t1, o1)
    /\ match o1 with
       | ONext s' => exists t2, run uo bo O f r s' = (t2, o)
       | OBr l s' => o = OBr l s'
       | ORet s' => o = ORet s'
       | OTrap => o = OTrap
       | OFuel => o = OFuel
       end.
Proof.
  intros f n r s tr o E. cbn [run] in E.
  destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1]. exists t1, o1. split; [reflexivity |].
  destruct o1 as [s1 | l s1 | s1 | |]; try (injection E as _ <-; reflexivity).
  destruct (run uo bo O f r s1) as [t2 o2]. injection E as _ <-. exists t2. reflexivity.
Qed.

(* `if c then return v`, entered on the stack `[c]`: out of fuel; or the
   return, on a value that is not 0; or what follows, on 0. *)
Lemma ret_if : forall f pos p v rest c loc m glo ev tr o,
  run uo bo O (S f) (NIf pos false false (ret p v) [] :: rest) (mkC loc [c] m glo ev) = (tr, o) ->
  o = OFuel
  \/ (u32 c <> 0 /\ o = ORet (mkC loc [v] m glo ev))
  \/ (u32 c = 0 /\ exists t2, run uo bo O f rest (mkC loc [] m glo ev) = (t2, o)).
Proof.
  intros f pos p v rest c loc m glo ev tr o E.
  apply (run_if uo bo O) in E. destruct E as (tb & ob & Eb & Hrest).
  destruct (u32 c =? 0) eqn:Ec.
  - apply Z.eqb_eq in Ec. destruct f as [|f]; cbn [run] in Eb; injection Eb as _ <-.
    + cbn [leave] in Hrest. left. exact Hrest.
    + cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
      rewrite with_stk_mk in Hrest. right. right. split; [exact Ec | exact Hrest].
  - apply Z.eqb_neq in Ec. unfold ret in Eb.
    destruct f as [|f]; [cbn [run] in Eb; injection Eb as _ <-; cbn [leave] in Hrest; left; exact Hrest |].
    cbn [run node_run pstep1 with_stk cloc cstk cmem cglo cev] in Eb.
    destruct f as [|f]; cbn [run node_run] in Eb; injection Eb as _ <-; cbn [leave] in Hrest.
    + left. exact Hrest.
    + right. left. split; [exact Ec | exact Hrest].
Qed.

(* ── two strings of the same length ── *)

(* The memory (the routine writes none of it), the two addresses, and the
   one length. *)
Variable mem : Z -> Z.
Variable a b n : Z.
Hypothesis Ha : 0 <= a /\ a + 12 + n < M32.
Hypothesis Hb : 0 <= b /\ b + 12 + n < M32.

Definition same : Prop := forall i, 0 <= i < n -> mbyte mem (a + 12 + i) = mbyte mem (b + 12 + i).

(* `k` bytes are compared and are the same. *)
Definition INV (k : Z) (loc : Z -> Z) : Prop :=
  u32 (loc 0) = a /\ u32 (loc 1) = b /\ u32 (loc 2) = n /\ u32 (loc 3) = k /\ 0 <= k <= n
  /\ (forall i, 0 <= i < k -> mbyte mem (a + 12 + i) = mbyte mem (b + 12 + i)).

Lemma inv_step : forall k loc w,
  INV k loc -> 0 < w -> k + w <= n ->
  (forall i, k <= i < k + w -> mbyte mem (a + 12 + i) = mbyte mem (b + 12 + i)) ->
  INV (k + w) (upd_loc loc 3 ((u32 (loc 3) + w) mod M32)).
Proof.
  intros k loc w (H0 & H1 & H2 & H3 & Hk & Heq) Hw Hle Hnew.
  unfold INV, upd_loc. change (3 =? 0) with false. change (3 =? 1) with false.
  change (3 =? 2) with false. change (3 =? 3) with true. cbv iota.
  split; [exact H0 |]. split; [exact H1 |]. split; [exact H2 |].
  split; [rewrite H3; rewrite Z.mod_small by lia; apply u32_small; lia |].
  split; [lia |].
  intros i Hi. destruct (Z.lt_ge_cases i k) as [Hlt | Hge]; [apply Heq; lia | apply Hnew; lia].
Qed.

(* What a `return` of the routine leaves. *)
Definition answer (o : outcome) : Prop :=
  match o with
  | ORet s' => cmem s' = mem /\ (cstk s' = [1] /\ same \/ cstk s' = [0] /\ ~ same)
  | _ => False
  end.

(* ── eight bytes at a time ── *)

Definition bpost8 (k : Z) (ob : outcome) : Prop :=
  match ob with
  | OBr 0%nat s' => cmem s' = mem /\ INV (k + 8) (cloc s')
  | OBr 1%nat s' => cmem s' = mem /\ INV k (cloc s')
  | ORet s' => answer (ORet s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma body8_ok : forall f loc glo ev t ob k,
  run uo bo O f body8 (mkC loc [] mem glo ev) = (t, ob) -> INV k loc -> bpost8 k ob.
Proof.
  intros f loc glo ev t ob k E HI. unfold body8 in E.
  pose proof HI as (H0 & H1 & H2 & H3 & Hk & Heq).
  destruct (seg_end uo bo O seg8a _ f _ t ob E) as [[-> | ->] | (s1 & f1 & t1 & Hp & Hr)]; try exact I.
  rewrite seg8a_steps in Hp. got Hp.
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
  cbn [run node_run cstk] in Hr. rewrite H2, H3 in Hr.
  assert (E8 : u32 ((k + 8) mod M32) = k + 8) by (rewrite Z.mod_small by lia; apply u32_small; lia).
  rewrite E8 in Hr.
  destruct (n <? k + 8) eqn:Elt.
  - (* fewer than eight are left: out, to the block *)
    change (u32 1 =? 0) with false in Hr. cbv iota in Hr. injection Hr as _ <-.
    cbn [bpost8 with_stk cloc cmem]. split; [reflexivity | exact HI].
  - change (u32 0 =? 0) with true in Hr. cbv iota in Hr. rewrite with_stk_mk in Hr.
    destruct (run uo bo O f1 _ _) as [t2 o2] eqn:E2 in Hr. injection Hr as _ <-.
    apply Z.ltb_ge in Elt.
    destruct (seg_end uo bo O seg8b _ f1 _ t2 o2 E2) as [[-> | ->] | (s2 & f2 & t3 & Hp & Hr)]; try exact I.
    rewrite seg8b_steps in Hp. got Hp.
    destruct f2 as [|f2]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
    rewrite H0, H1, H3 in Hr.
    rewrite (u32_small ((a + k) mod M32)) in Hr by (rewrite Z.mod_small; lia).
    rewrite (u32_small ((b + k) mod M32)) in Hr by (rewrite Z.mod_small; lia).
    rewrite (Z.mod_small (a + k)), (Z.mod_small (b + k)) in Hr by lia.
    pose proof (mle_bound mem 8 (a + k + 12)) as Ba. pose proof (mle_bound mem 8 (b + k + 12)) as Bb.
    change (256 ^ Z.of_nat 8) with M64 in Ba, Bb.
    unfold u64 in Hr. rewrite (Z.mod_small _ M64 Ba), (Z.mod_small _ M64 Bb) in Hr.
    destruct (mle mem 8 (a + k + 12) =? mle mem 8 (b + k + 12)) eqn:E64.
    + (* the same eight *)
      apply Z.eqb_eq in E64.
      destruct (ret_if _ _ _ _ _ _ _ _ _ _ _ _ Hr) as [-> | [(Hc & _) | (_ & t4 & E4)]];
        [exact I | exfalso; apply Hc; reflexivity |].
      destruct (seg_end uo bo O seg8c _ f2 _ t4 o2 E4) as [[-> | ->] | (s3 & f3 & t5 & Hp & Hr3)]; try exact I.
      rewrite seg8c_steps in Hp. got Hp.
      destruct f3 as [|f3]; [cbn [run] in Hr3; injection Hr3 as _ <-; exact I |].
      cbn [run node_run] in Hr3. injection Hr3 as _ <-.
      cbn [bpost8 cloc cmem]. split; [reflexivity |].
      apply (inv_step k loc 8 HI); [lia | lia |].
      intros i Hi.
      pose proof (mle_byte mem 8 (a + k + 12) (Z.to_nat (i - k)) ltac:(lia)) as Xa.
      pose proof (mle_byte mem 8 (b + k + 12) (Z.to_nat (i - k)) ltac:(lia)) as Xb.
      rewrite Z2Nat.id in Xa, Xb by lia.
      replace (a + k + 12 + (i - k)) with (a + 12 + i) in Xa by lia.
      replace (b + k + 12 + (i - k)) with (b + 12 + i) in Xb by lia.
      rewrite <- Xa, <- Xb, E64. reflexivity.
    + (* eight that differ *)
      apply Z.eqb_neq in E64.
      destruct (ret_if _ _ _ _ _ _ _ _ _ _ _ _ Hr) as [-> | [(_ & ->) | (Hc & _)]];
        [exact I | | discriminate Hc].
      cbn [bpost8 answer cmem cstk]. split; [reflexivity |]. right. split; [reflexivity |].
      intro Hsame. apply E64. apply mle_same. intros i Hi.
      replace (a + k + 12 + Z.of_nat i) with (a + 12 + (k + Z.of_nat i)) by lia.
      replace (b + k + 12 + Z.of_nat i) with (b + 12 + (k + Z.of_nat i)) by lia.
      apply Hsame. lia.
Qed.

Definition lpost8 (o : outcome) : Prop :=
  match o with
  | OBr 0%nat s' => cmem s' = mem /\ exists k, INV k (cloc s')
  | ORet s' => answer (ORet s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma loop8_ok : forall f loc glo ev tr o k,
  run uo bo O f [NLoop 38 false body8] (mkC loc [] mem glo ev) = (tr, o) -> INV k loc -> lpost8 o.
Proof.
  induction f as [|f IH]; intros loc glo ev tr o k E HI.
  - cbn [run] in E. injection E as _ <-. exact I.
  - destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn1 & Ho). clear E.
    cbn [node_run cstk] in Hn1. rewrite with_stk_mk in Hn1.
    destruct (run uo bo O f body8 _) as [t ob] eqn:Eb in Hn1.
    pose proof (body8_ok f loc glo ev t ob k Eb HI) as Hb0.
    destruct ob as [s1 | [|[|l]] s1 | s1 | |]; cbn [bpost8] in Hb0; try contradiction.
    + (* a branch to the loop *)
      destruct Hb0 as (Hm & HI'). destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cmem cloc] in Hm, HI'.
      subst mem1. rewrite with_stk_mk in Hn1.
      destruct (run uo bo O f [NLoop 38 false body8] _) as [t' o'] eqn:E' in Hn1. injection Hn1 as _ <-.
      pose proof (IH loc1 glo1 ev1 t' o' (k + 8) E' HI') as Hl.
      destruct Ho as [-> | (s' & -> & _)]; [exact Hl | exact (False_ind _ Hl)].
    + (* a branch out, to the block *)
      cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [| discriminate Ex].
      cbn [lpost8]. destruct Hb0 as (Hm & HI'). split; [exact Hm | exists k; exact HI'].
    + (* a return *)
      cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [| discriminate Ex]. exact Hb0.
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
Qed.

(* The block around that loop, as one instruction of a list. *)
Definition bl8 (o : outcome) : Prop :=
  match o with
  | ONext s' => cstk s' = [] /\ cmem s' = mem /\ exists k, INV k (cloc s')
  | ORet s' => answer (ORet s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma block8_node : forall f loc glo ev t o1 k,
  node_run uo bo O (run uo bo O f) (NBlock 36 false [NLoop 38 false body8]) (mkC loc [] mem glo ev) = (t, o1) ->
  INV k loc -> bl8 o1.
Proof.
  intros f loc glo ev t o1 k E HI. cbn [node_run cstk] in E. rewrite with_stk_mk in E.
  destruct (run uo bo O f [NLoop 38 false body8] _) as [t' ol] eqn:El in E. injection E as _ <-.
  pose proof (loop8_ok f loc glo ev t' ol k El HI) as Hl.
  destruct ol as [s1 | [|l] s1 | s1 | |]; cbn [lpost8] in Hl; try contradiction.
  - destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cloc cmem] in Hl.
    cbn [leave]. unfold leave_at. cbn [arity Nat.leb cstk firstn app]. rewrite with_stk_mk.
    cbn [bl8 cstk cloc cmem]. split; [reflexivity | exact Hl].
  - cbn [leave bl8]. exact Hl.
  - exact I.
  - exact I.
Qed.

(* ── one byte at a time ── *)

Definition bpost1 (k : Z) (ob : outcome) : Prop :=
  match ob with
  | OBr 0%nat s' => cmem s' = mem /\ INV (k + 1) (cloc s')
  | ORet s' => answer (ORet s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma body1_ok : forall f loc glo ev t ob k,
  run uo bo O f body1 (mkC loc [] mem glo ev) = (t, ob) -> INV k loc -> bpost1 k ob.
Proof.
  intros f loc glo ev t ob k E HI. unfold body1 in E.
  pose proof HI as (H0 & H1 & H2 & H3 & Hk & Heq).
  destruct (seg_end uo bo O seg1a _ f _ t ob E) as [[-> | ->] | (s1 & f1 & t1 & Hp & Hr)]; try exact I.
  rewrite seg1a_steps in Hp. got Hp.
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
  rewrite H2, H3 in Hr.
  destruct (k <? n) eqn:Elt.
  - (* bytes are left *)
    apply Z.ltb_lt in Elt.
    destruct (ret_if _ _ _ _ _ _ _ _ _ _ _ _ Hr) as [-> | [(Hc & _) | (_ & t2 & E2)]];
      [exact I | exfalso; apply Hc; reflexivity |].
    destruct (seg_end uo bo O seg1b _ f1 _ t2 ob E2) as [[-> | ->] | (s2 & f2 & t3 & Hp & Hr2)]; try exact I.
    rewrite seg1b_steps in Hp. got Hp.
    destruct f2 as [|f2]; [cbn [run] in Hr2; injection Hr2 as _ <-; exact I |].
    rewrite H0, H1, H3 in Hr2.
    rewrite (u32_small ((a + k) mod M32)) in Hr2 by (rewrite Z.mod_small; lia).
    rewrite (u32_small ((b + k) mod M32)) in Hr2 by (rewrite Z.mod_small; lia).
    rewrite (Z.mod_small (a + k)), (Z.mod_small (b + k)) in Hr2 by lia.
    rewrite !mle1 in Hr2.
    pose proof (mbyte_range mem (a + k + 12)) as Ba. pose proof (mbyte_range mem (b + k + 12)) as Bb.
    rewrite (u32_small (mbyte mem (a + k + 12))) in Hr2 by (unfold M32; lia).
    rewrite (u32_small (mbyte mem (b + k + 12))) in Hr2 by (unfold M32; lia).
    destruct (mbyte mem (a + k + 12) =? mbyte mem (b + k + 12)) eqn:E1.
    + (* the same byte *)
      apply Z.eqb_eq in E1.
      destruct (ret_if _ _ _ _ _ _ _ _ _ _ _ _ Hr2) as [-> | [(Hc & _) | (_ & t4 & E4)]];
        [exact I | exfalso; apply Hc; reflexivity |].
      destruct (seg_end uo bo O seg1c _ f2 _ t4 ob E4) as [[-> | ->] | (s3 & f3 & t5 & Hp & Hr3)]; try exact I.
      rewrite seg1c_steps in Hp. got Hp.
      destruct f3 as [|f3]; [cbn [run] in Hr3; injection Hr3 as _ <-; exact I |].
      cbn [run node_run] in Hr3. injection Hr3 as _ <-.
      cbn [bpost1 cloc cmem]. split; [reflexivity |].
      apply (inv_step k loc 1 HI); [lia | lia |].
      intros i Hi. replace i with k by lia.
      replace (a + 12 + k) with (a + k + 12) by lia. replace (b + 12 + k) with (b + k + 12) by lia. exact E1.
    + (* a byte that differs *)
      apply Z.eqb_neq in E1.
      destruct (ret_if _ _ _ _ _ _ _ _ _ _ _ _ Hr2) as [-> | [(_ & ->) | (Hc & _)]];
        [exact I | | discriminate Hc].
      cbn [bpost1 answer cmem cstk]. split; [reflexivity |]. right. split; [reflexivity |].
      intro Hsame. apply E1.
      replace (a + k + 12) with (a + 12 + k) by lia. replace (b + k + 12) with (b + 12 + k) by lia.
      apply Hsame. lia.
  - (* none is left: every byte was the same *)
    apply Z.ltb_ge in Elt.
    destruct (ret_if _ _ _ _ _ _ _ _ _ _ _ _ Hr) as [-> | [(_ & ->) | (Hc & _)]];
      [exact I | | discriminate Hc].
    cbn [bpost1 answer cmem cstk]. split; [reflexivity |]. left. split; [reflexivity |].
    intros i Hi. apply Heq. lia.
Qed.

(* The last loop is left by a `return` and by no other way that ends in a
   state. *)
Definition lpost1 (o : outcome) : Prop :=
  match o with
  | ORet s' => answer (ORet s')
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma loop1_ok : forall f loc glo ev tr o k,
  run uo bo O f [NLoop 84 false body1] (mkC loc [] mem glo ev) = (tr, o) -> INV k loc -> lpost1 o.
Proof.
  induction f as [|f IH]; intros loc glo ev tr o k E HI.
  - cbn [run] in E. injection E as _ <-. exact I.
  - destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn1 & Ho). clear E.
    cbn [node_run cstk] in Hn1. rewrite with_stk_mk in Hn1.
    destruct (run uo bo O f body1 _) as [t ob] eqn:Eb in Hn1.
    pose proof (body1_ok f loc glo ev t ob k Eb HI) as Hb0.
    destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [bpost1] in Hb0; try contradiction.
    + destruct Hb0 as (Hm & HI'). destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cmem cloc] in Hm, HI'.
      subst mem1. rewrite with_stk_mk in Hn1.
      destruct (run uo bo O f [NLoop 84 false body1] _) as [t' o'] eqn:E' in Hn1. injection Hn1 as _ <-.
      pose proof (IH loc1 glo1 ev1 t' o' (k + 1) E' HI') as Hl.
      destruct Ho as [-> | (s' & -> & _)]; [exact Hl | exact (False_ind _ Hl)].
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [| discriminate Ex]. exact Hb0.
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
Qed.

Lemma loop1_node : forall f loc glo ev t o1 k,
  node_run uo bo O (run uo bo O f) (NLoop 84 false body1) (mkC loc [] mem glo ev) = (t, o1) ->
  INV k loc -> lpost1 o1.
Proof.
  intros f loc glo ev t o1 k E HI. cbn [node_run cstk] in E. rewrite with_stk_mk in E.
  destruct (run uo bo O f body1 _) as [t' ob] eqn:Eb in E.
  pose proof (body1_ok f loc glo ev t' ob k Eb HI) as Hb0.
  destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [bpost1] in Hb0; try contradiction.
  - destruct Hb0 as (Hm & HI'). destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cmem cloc] in Hm, HI'.
    subst mem1. rewrite with_stk_mk in E.
    destruct (run uo bo O f [NLoop 84 false body1] _) as [t2 o2] eqn:E2 in E. injection E as _ <-.
    exact (loop1_ok f loc1 glo1 ev1 t2 o2 (k + 1) E2 HI').
  - cbn [leave] in E. injection E as _ <-. exact Hb0.
  - cbn [leave] in E. injection E as _ <-. exact I.
  - cbn [leave] in E. injection E as _ <-. exact I.
Qed.

(* From the first loop on: the block, then the last loop, then the path no
   run takes. *)
Lemma loops_ok : forall f loc glo ev tr o,
  run uo bo O f (NBlock 36 false [NLoop 38 false body8] :: NLoop 84 false body1 :: tail) (mkC loc [] mem glo ev)
  = (tr, o) ->
  INV 0 loc -> forall s', outst o s' -> answer o.
Proof.
  intros f loc glo ev tr o E HI s' Hs'.
  destruct f as [|f]; [cbn [run] in E; injection E as _ <-; destruct Hs' |].
  destruct (run_cons f _ _ _ tr o E) as (t1 & o1 & Hn1 & Hgo).
  pose proof (block8_node f loc glo ev t1 o1 0 Hn1 HI) as Hb0.
  destruct o1 as [s1 | l s1 | s1 | |]; cbn [bl8] in Hb0; try contradiction.
  - destruct Hb0 as (Hstk & Hm & k & HI'). destruct Hgo as (t2 & E2).
    destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cstk cmem cloc] in Hstk, Hm, HI'. subst stk1 mem1.
    destruct f as [|f]; [cbn [run] in E2; injection E2 as _ <-; destruct Hs' |].
    destruct (run_cons f _ _ _ t2 o E2) as (t3 & o3 & Hn3 & Hgo3).
    pose proof (loop1_node f loc1 glo1 ev1 t3 o3 k Hn3 HI') as Hl.
    destruct o3 as [s3 | l s3 | s3 | |]; cbn [lpost1] in Hl; try contradiction.
    + subst o. exact Hl.
    + subst o. destruct Hs'.
    + subst o. destruct Hs'.
  - subst o. exact Hb0.
  - subst o. destruct Hs'.
  - subst o. destruct Hs'.
Qed.

End StrEq.

(* What the routine answers about: the two lengths the same, and every byte
   of the one the byte of the other at the same place. *)
Definition equal_strings (mem : Z -> Z) (a b la lb : Z) : Prop :=
  la = lb /\ forall i, 0 <= i < la -> mbyte mem (a + 12 + i) = mbyte mem (b + 12 + i).

Theorem streq_ends : forall uo bo O x f s tr o,
  run uo bo O f (streq_tree x) s = (tr, o) ->
  cstk s = [] ->
  forall a b la lb,
    a = u32 (cloc s 0) -> b = u32 (cloc s 1) ->
    la = u32 (mload (cmem s) 40 (a + 4)) -> lb = u32 (mload (cmem s) 40 (b + 4)) ->
    a + 12 + la < M32 -> b + 12 + lb < M32 ->
    forall s', outst o s' ->
      o = ORet s' /\ cmem s' = cmem s
      /\ (cstk s' = [1] /\ equal_strings (cmem s) a b la lb
          \/ cstk s' = [0] /\ ~ equal_strings (cmem s) a b la lb).
Proof.
  intros uo bo O x f [loc stk mem glo ev] tr o E Hs a b la lb Ea Eb Ela Elb Ha Hb s' Hs'.
  cbn [cstk cloc cmem] in *. subst stk.
  pose proof (u32_range (loc 0)) as Ba. pose proof (u32_range (loc 1)) as Bb.
  pose proof (u32_range (mload mem 40 (a + 4))) as Bla. pose proof (u32_range (mload mem 40 (b + 4))) as Blb.
  rewrite <- Ea in Ba. rewrite <- Eb in Bb. rewrite <- Ela in Bla. rewrite <- Elb in Blb.
  unfold streq_tree in E.
  (* the same address *)
  destruct (seg_end uo bo O (segH) _ f _ tr o E) as [[-> | ->] | (sH & fH & tH & Hp & E1)]; try (destruct Hs').
  rewrite segH_steps in Hp. got Hp. rewrite <- Ea, <- Eb in E1.
  destruct fH as [|fH]; [cbn [run] in E1; injection E1 as _ <-; destruct Hs' |].
  destruct (a =? b) eqn:Eab.
  { apply Z.eqb_eq in Eab.
    destruct (ret_if uo bo O _ _ _ _ _ _ _ _ _ _ _ _ E1) as [-> | [(_ & ->) | (Hc & _)]];
      [destruct Hs' | | discriminate Hc].
    cbn [outst] in Hs'. subst s'. cbn [cmem cstk].
    split; [reflexivity |]. split; [reflexivity |]. left. split; [reflexivity |].
    split; [rewrite Ela, Elb, Eab; reflexivity | intros i _; rewrite Eab; reflexivity]. }
  apply Z.eqb_neq in Eab.
  destruct (ret_if uo bo O _ _ _ _ _ _ _ _ _ _ _ _ E1) as [-> | [(Hc & _) | (_ & t2 & E2)]];
    [destruct Hs' | exfalso; apply Hc; reflexivity |].
  (* two lengths that differ *)
  destruct (seg_end uo bo O segB _ fH _ t2 o E2) as [[-> | ->] | (sB & fB & tB & Hp & E3)]; try (destruct Hs').
  rewrite segB_steps in Hp. got Hp. rewrite <- Ea, <- Eb, <- Ela, <- Elb in E3.
  destruct fB as [|fB]; [cbn [run] in E3; injection E3 as _ <-; destruct Hs' |].
  destruct (la =? lb) eqn:Ell.
  2:{ apply Z.eqb_neq in Ell.
      destruct (ret_if uo bo O _ _ _ _ _ _ _ _ _ _ _ _ E3) as [-> | [(_ & ->) | (Hc & _)]];
        [destruct Hs' | | discriminate Hc].
      cbn [outst] in Hs'. subst s'. cbn [cmem cstk].
      split; [reflexivity |]. split; [reflexivity |]. right. split; [reflexivity |].
      intros (Hl & _). exact (Ell Hl). }
  apply Z.eqb_eq in Ell.
  destruct (ret_if uo bo O _ _ _ _ _ _ _ _ _ _ _ _ E3) as [-> | [(Hc & _) | (_ & t4 & E4)]];
    [destruct Hs' | exfalso; apply Hc; reflexivity |].
  (* the same length: the bytes *)
  destruct (seg_end uo bo O segC _ fB _ t4 o E4) as [[-> | ->] | (sC & fC & tC & Hp & E5)]; try (destruct Hs').
  rewrite segC_steps in Hp. got Hp.
  set (lc := upd_loc (upd_loc loc 2 (mload mem 40 (a + 4))) 3 0) in *.
  assert (HI : INV mem a b la 0 lc).
  { unfold INV. change (lc 0) with (loc 0). change (lc 1) with (loc 1).
    change (lc 2) with (mload mem 40 (a + 4)). change (lc 3) with 0.
    split; [symmetry; exact Ea |]. split; [symmetry; exact Eb |]. split; [symmetry; exact Ela |].
    split; [reflexivity |]. split; [lia |]. intros i Hi. lia. }
  pose proof (loops_ok uo bo O x mem a b la ltac:(lia) ltac:(lia) fC lc glo ev tC o E5 HI s' Hs') as Hans.
  destruct o as [s1 | l s1 | s1 | |]; cbn [answer] in Hans; try contradiction.
  cbn [outst] in Hs'. subst s1. destruct Hans as (Hm & Hv).
  split; [reflexivity |]. split; [exact Hm |].
  destruct Hv as [(Hv & Hsame) | (Hv & Hdiff)].
  - left. split; [exact Hv |]. split; [exact Ell | exact Hsame].
  - right. split; [exact Hv |]. intros (_ & Hsame). exact (Hdiff Hsame).
Qed.

Print Assumptions streq_ends.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine: the tree the kernel reads from
   the module's own bytes for that index is `streq_tree x`. *)
Definition module_streqs (wasm : list Z) (f x : Z) : Prop := module_tree wasm f = Some (streq_tree x).

Theorem module_streq_ends : forall wasm f x,
  module_streqs wasm f x ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    cstk s = [] ->
    let a := u32 (cloc s 0) in
    let b := u32 (cloc s 1) in
    let la := u32 (mload (cmem s) 40 (a + 4)) in
    let lb := u32 (mload (cmem s) 40 (b + 4)) in
    a + 12 + la < M32 -> b + 12 + lb < M32 ->
    forall s', outst o s' ->
      o = ORet s' /\ cmem s' = cmem s
      /\ (cstk s' = [1] /\ equal_strings (cmem s) a b la lb
          \/ cstk s' = [0] /\ ~ equal_strings (cmem s) a b la lb).
Proof.
  intros wasm f x Ht tree Ht' uo bo O fuel s tr o E Hs a b la lb Ha Hb s' Hs'.
  unfold module_streqs in Ht. rewrite Ht in Ht'. injection Ht' as <-.
  exact (streq_ends uo bo O x fuel s tr o E Hs a b la lb eq_refl eq_refl eq_refl eq_refl Ha Hb s' Hs').
Qed.

Definition streqs_all (wasm : list Z) (fs : list (Z * Z)) : list (Z * Z * bool) :=
  let MT := module_trees wasm in
  map (fun fc => (fst fc, snd fc,
                  match tab MT (fst fc) with Some t => tree_eqb t (streq_tree (snd fc)) | None => false end)) fs.

Theorem streqs_all_sound : forall wasm fs f x,
  In (f, x, true) (streqs_all wasm fs) -> module_streqs wasm f x.
Proof.
  intros wasm fs f x H. unfold streqs_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([f' x'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E].
  apply tree_eqb_eq in E. subst t.
  exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
Qed.

Print Assumptions module_streq_ends.
Print Assumptions streqs_all_sound.
