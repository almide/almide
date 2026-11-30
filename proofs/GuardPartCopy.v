(* Probe, not a gate: the routine that copies bytes, its BODY proved on the
   reference run.

   As proofs/GuardPartPrint.v: the routine is the tree GuardFunction.v's
   `module_tree` reads from a module's own bytes, and the theorem is about
   GuardWasmRef.v's `run` of that tree.

   The routine: `(dst, src, len) -> ()`. Under sixteen bytes it copies eight
   bytes if eight are left, four if four are left, and the rest one by one;
   from sixteen on it is one `memory.copy`.

     `copy_tree`     the tree, as the kernel reads it from a module (it holds
                     no constant that differs between modules)
     `copy_ends`     in EVERY run of it that ends in a state -- any fuel --
                     from a state whose first three locals name two ranges of
                     `len` bytes that lie in the address space and do not
                     overlap: every byte of the destination is the byte the
                     source had at the same place when the routine was entered,
                     and every other byte of memory is as it was.

   What it does NOT say. That the run ends (a run out of fuel ends in no
   state). Anything of two ranges that overlap (the routine's small path
   copies forward: with `dst` above `src` and overlapping it would smear).
   Anything when the source's range ends at the very top of the address
   space (`src + len = 2^32`): the routine's own end pointer is then 0, and
   its byte loop stops at once. The destination's range may end there. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint.
Import ListNotations.
Open Scope Z_scope.

(* ══ BYTES OF A NUMBER READ FROM MEMORY ════════════════════════════════ *)

(* Byte `i` of the `n` bytes read at `a` is the byte at `a + i`. *)
Lemma mle_byte : forall m n a i, (i < n)%nat ->
  (mle m n a / 256 ^ Z.of_nat i) mod 256 = mbyte m (a + Z.of_nat i).
Proof.
  intros m n. induction n as [|n IH]; intros a i Hi; [lia |].
  cbn [mle]. pose proof (mbyte_range m a) as Hb.
  destruct i as [|i].
  - change (Z.of_nat 0) with 0. change (256 ^ 0) with 1. rewrite Z.div_1_r, Z.add_0_r.
    replace (mbyte m a + 256 * mle m n (a + 1)) with (mbyte m a + mle m n (a + 1) * 256) by lia.
    rewrite Z_mod_plus_full. apply Z.mod_small. exact Hb.
  - rewrite Nat2Z.inj_succ, Z.pow_succ_r by lia.
    rewrite <- Z.div_div by lia.
    replace ((mbyte m a + 256 * mle m n (a + 1)) / 256) with (mle m n (a + 1)).
    + rewrite (IH (a + 1) i ltac:(lia)). f_equal. lia.
    + replace (mbyte m a + 256 * mle m n (a + 1)) with (mle m n (a + 1) * 256 + mbyte m a) by lia.
      rewrite Z.div_add_l by lia. rewrite (Z.div_small _ _ Hb). lia.
Qed.

(* `w` bytes read at `s` and stored at `d`: each byte of the destination is
   the byte the source had; every other byte is as it was. *)
Lemma copied_bytes : forall m (w : nat) d s x,
  d <= x < d + Z.of_nat w ->
  mbyte (mstore m (Z.of_nat w) d (mle m w s)) x = mbyte m (s + (x - d)).
Proof.
  intros m w d s x Hx. unfold mbyte at 1. unfold mstore.
  replace ((d <=? x) && (x <? d + Z.of_nat w)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  rewrite Z.mod_mod by lia.
  replace (x - d) with (Z.of_nat (Z.to_nat (x - d))) at 1 by (rewrite Z2Nat.id; lia).
  rewrite (mle_byte m w s (Z.to_nat (x - d)) ltac:(lia)). rewrite Z2Nat.id by lia. reflexivity.
Qed.

Lemma stored_out : forall m w d v x, ~ (d <= x < d + w) -> mstore m w d v x = m x.
Proof.
  intros m w d v x H. unfold mstore.
  replace ((d <=? x) && (x <? d + w)) with false; [reflexivity |].
  symmetry. apply andb_false_iff.
  destruct (Z.leb_spec d x) as [H1 | H1]; [right; apply Z.ltb_ge; lia | left; reflexivity].
Qed.

(* ══ THE ROUTINE ═══════════════════════════════════════════════════════ *)

Section Copy.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition segH : list (nat * plain) := [(0%nat, QGet 2); (2%nat, QConst 16); (4%nat, QBin 73)].
Definition segA : list (nat * plain) :=
  [(7%nat, QGet 1); (9%nat, QGet 2); (11%nat, QBin 106); (12%nat, QSet 3); (14%nat, QGet 3);
   (16%nat, QGet 1); (18%nat, QBin 107); (19%nat, QConst 8); (21%nat, QBin 79)].
Definition seg8 : list (nat * plain) :=
  [(24%nat, QGet 0); (26%nat, QGet 1); (28%nat, QLoad 41 0); (31%nat, QStore 55 0);
   (34%nat, QGet 0); (36%nat, QConst 8); (38%nat, QBin 106); (39%nat, QSet 0);
   (41%nat, QGet 1); (43%nat, QConst 8); (45%nat, QBin 106); (46%nat, QSet 1)].
Definition segB : list (nat * plain) :=
  [(49%nat, QGet 3); (51%nat, QGet 1); (53%nat, QBin 107); (54%nat, QConst 4); (56%nat, QBin 79)].
Definition seg4 : list (nat * plain) :=
  [(59%nat, QGet 0); (61%nat, QGet 1); (63%nat, QLoad 40 0); (66%nat, QStore 54 0);
   (69%nat, QGet 0); (71%nat, QConst 4); (73%nat, QBin 106); (74%nat, QSet 0);
   (76%nat, QGet 1); (78%nat, QConst 4); (80%nat, QBin 106); (81%nat, QSet 1)].
Definition segL1 : list (nat * plain) := [(88%nat, QGet 1); (90%nat, QGet 3); (92%nat, QBin 79)].
Definition segL2 : list (nat * plain) :=
  [(95%nat, QGet 0); (97%nat, QGet 1); (99%nat, QLoad 45 0); (102%nat, QStore 58 0);
   (105%nat, QGet 0); (107%nat, QConst 1); (109%nat, QBin 106); (110%nat, QSet 0);
   (112%nat, QGet 1); (114%nat, QConst 1); (116%nat, QBin 106); (117%nat, QSet 1)].
Definition segE : list (nat * plain) := [(124%nat, QGet 0); (126%nat, QGet 1); (128%nat, QGet 2); (130%nat, QCopy)].

Definition loop_body : list node := plains_of segL1 ++ NBrIf 93 1 :: plains_of segL2 ++ [NBr 119 0].

Definition small : list node :=
  plains_of segA ++ NIf 22 false false (plains_of seg8) [] :: plains_of segB
    ++ NIf 57 false false (plains_of seg4) [] :: [NBlock 84 false [NLoop 86 false loop_body]].

Definition copy_tree : list node := plains_of segH ++ [NIf 5 false true small (plains_of segE)].

(* ── what the segments do to a state ── *)

Lemma segH_steps : forall loc mem glo ev,
  psteps uo bo segH (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (loc 2) <? u32 16 then 1 else 0] mem glo ev).
Proof. reflexivity. Qed.

Lemma segA_steps : forall loc mem glo ev,
  psteps uo bo segA (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 3 ((u32 (loc 1) + u32 (loc 2)) mod M32))
              [if u32 ((u32 ((u32 (loc 1) + u32 (loc 2)) mod M32) - u32 (loc 1)) mod M32) <? 8 then 0 else 1]
              mem glo ev).
Proof. reflexivity. Qed.

Lemma segB_steps : forall loc mem glo ev,
  psteps uo bo segB (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 ((u32 (loc 3) - u32 (loc 1)) mod M32) <? 4 then 0 else 1] mem glo ev).
Proof. reflexivity. Qed.

Lemma segL1_steps : forall loc mem glo ev,
  psteps uo bo segL1 (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (loc 1) <? u32 (loc 3) then 0 else 1] mem glo ev).
Proof. reflexivity. Qed.

(* The three copies: `w` bytes read at the source and stored at the
   destination, and both addresses moved on by `w`. *)
Definition moved (loc : Z -> Z) (w : Z) : Z -> Z :=
  upd_loc (upd_loc loc 0 ((u32 (loc 0) + w) mod M32)) 1 ((u32 (loc 1) + w) mod M32).

Lemma seg8_steps : forall loc mem glo ev,
  psteps uo bo seg8 (mkC loc [] mem glo ev)
  = Some (mkC (moved loc 8) [] (mstore mem 8 (u32 (loc 0) + 0) (mle mem 8 (u32 (loc 1) + 0))) glo ev).
Proof. reflexivity. Qed.

Lemma seg4_steps : forall loc mem glo ev,
  psteps uo bo seg4 (mkC loc [] mem glo ev)
  = Some (mkC (moved loc 4) [] (mstore mem 4 (u32 (loc 0) + 0) (mle mem 4 (u32 (loc 1) + 0))) glo ev).
Proof. reflexivity. Qed.

Lemma segL2_steps : forall loc mem glo ev,
  psteps uo bo segL2 (mkC loc [] mem glo ev)
  = Some (mkC (moved loc 1) [] (mstore mem 1 (u32 (loc 0) + 0) (mle mem 1 (u32 (loc 1) + 0))) glo ev).
Proof. reflexivity. Qed.

Lemma segE_steps : forall loc mem glo ev,
  psteps uo bo segE (mkC loc [] mem glo ev)
  = Some (mkC loc [] (mcopy mem (u32 (loc 0)) (u32 (loc 1)) (u32 (loc 2))) glo ev).
Proof. reflexivity. Qed.

(* ── how a list ends (nothing is asked of its events here) ── *)

Lemma seg_end : forall ps rest f s tr o,
  run uo bo O f (plains_of ps ++ rest) s = (tr, o) ->
  (o = OFuel \/ o = OTrap)
  \/ exists s' f' tr2, psteps uo bo ps s = Some s' /\ run uo bo O f' rest s' = (tr2, o).
Proof.
  intros ps rest f s tr o E.
  destruct (run_seg uo bo O ps rest f s tr o E) as [[_ Ho] | (s' & f' & tr1 & tr2 & Hp & _ & Hr & _ & _)];
    [left; exact Ho |].
  right. exists s', f', tr2. split; assumption.
Qed.

Lemma plains_end : forall ps f s tr o,
  run uo bo O f (plains_of ps) s = (tr, o) ->
  (o = OFuel \/ o = OTrap) \/ exists s', psteps uo bo ps s = Some s' /\ o = ONext s'.
Proof.
  intros ps f s tr o E. rewrite <- (app_nil_r (plains_of ps)) in E.
  destruct (seg_end ps [] f s tr o E) as [Ho | (s' & f' & tr2 & Hp & Hr)]; [left; exact Ho |].
  destruct f' as [|f']; cbn [run] in Hr; injection Hr as _ <-;
    [left; left; reflexivity | right; exists s'; split; [exact Hp | reflexivity]].
Qed.

(* An `if` that leaves no value, entered on the stack `[c]`. *)
Lemma run_if : forall f pos he thn els rest c loc mem glo ev tr o,
  run uo bo O (S f) (NIf pos false he thn els :: rest) (mkC loc [c] mem glo ev) = (tr, o) ->
  exists tb ob,
    run uo bo O f (if u32 c =? 0 then els else thn) (mkC loc [] mem glo ev) = (tb, ob)
    /\ match leave false [] ob with
       | ONext s' => exists t2, run uo bo O f rest s' = (t2, o)
       | OBr l s' => o = OBr l s'
       | ORet s' => o = ORet s'
       | OTrap => o = OTrap
       | OFuel => o = OFuel
       end.
Proof.
  intros f pos he thn els rest c loc mem glo ev tr o E. cbn [run node_run cstk] in E.
  rewrite with_stk_mk in E.
  destruct (run uo bo O f (if u32 c =? 0 then els else thn) _) as [tb ob] eqn:Eb in E.
  exists tb, ob. split; [exact Eb |].
  destruct (leave false [] ob) as [s' | l s' | s' | |]; try (injection E as _ <-; reflexivity).
  destruct (run uo bo O f rest s') as [t2 o2] eqn:E2. injection E as _ <-. exists t2. reflexivity.
Qed.

(* Leaving a block or an `if` of no value: the state it was left in, but for
   the stack. *)
Lemma leave_state : forall ob s',
  outst (leave false [] ob) s' -> exists s1, outst ob s1 /\ cloc s' = cloc s1 /\ cmem s' = cmem s1.
Proof.
  intros ob s' H. destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [leave] in H;
    try (unfold leave_at in H; cbn [arity Nat.leb] in H); cbn [outst] in H; try contradiction; subst s';
    exists s1; repeat split.
Qed.

(* A list with nothing after it ends as what came before it did. *)
Lemma end_nil : forall f o1 o,
  match o1 with
  | ONext s' => exists t2, run uo bo O f [] s' = (t2, o)
  | OBr l s' => o = OBr l s'
  | ORet s' => o = ORet s'
  | OTrap => o = OTrap
  | OFuel => o = OFuel
  end ->
  forall s', outst o s' -> outst o1 s'.
Proof.
  intros f o1 o H s' Hs'. destruct o1 as [s1 | l s1 | s1 | |]; try (subst o; exact Hs').
  destruct H as (t2 & E). destruct f as [|f]; cbn [run] in E; injection E as _ <-; [destruct Hs' | exact Hs'].
Qed.

(* ── the two ranges, and what has been copied so far ── *)

(* The memory the routine was entered with; the destination's address, the
   source's, and how many bytes. *)
Variable m0 : Z -> Z.
Variable d0 s0 n : Z.
Hypothesis Hrange : 0 <= d0 /\ 0 <= s0 /\ 0 <= n /\ d0 + n <= M32 /\ s0 + n < M32.
Hypothesis Hapart : d0 + n <= s0 \/ s0 + n <= d0.

(* `k` bytes are copied: the end pointer, the two addresses moved on by `k`,
   the first `k` bytes of the destination as the source had them, every other
   byte as it was. *)
Definition CS (k : Z) (loc mem : Z -> Z) : Prop :=
  0 <= k <= n /\ u32 (loc 3) = s0 + n /\ u32 (loc 1) = s0 + k /\ u32 (loc 0) = (d0 + k) mod M32
  /\ (forall x, d0 <= x < d0 + k -> mbyte mem x = mbyte m0 (s0 + (x - d0)))
  /\ (forall x, ~ (d0 <= x < d0 + k) -> mem x = m0 x).

Lemma cs_step : forall k loc mem (w : nat),
  CS k loc mem -> (0 < w)%nat -> k + Z.of_nat w <= n ->
  CS (k + Z.of_nat w) (moved loc (Z.of_nat w))
     (mstore mem (Z.of_nat w) (u32 (loc 0) + 0) (mle mem w (u32 (loc 1) + 0))).
Proof.
  intros k loc mem w (Hk & H3 & H1 & H0 & Hc & Ho) Hw Hle.
  assert (E0 : u32 (loc 0) = d0 + k) by (rewrite H0; apply Z.mod_small; unfold M32 in *; lia).
  unfold CS, moved, upd_loc. cbv beta.
  change (1 =? 3) with false. change (0 =? 3) with false. change (1 =? 1) with true.
  change (0 =? 1) with false. change (1 =? 0) with false. change (0 =? 0) with true. cbv iota.
  rewrite E0, H1, !Z.add_0_r.
  split; [lia |]. split; [exact H3 |].
  split; [unfold u32; rewrite Z.mod_mod by (unfold M32; lia);
          rewrite Z.mod_small by (unfold M32 in *; lia); lia |].
  split; [unfold u32; rewrite Z.mod_mod by (unfold M32; lia); f_equal; lia |].
  split.
  - intros x Hx. destruct (Z.lt_ge_cases x (d0 + k)) as [Hlt | Hge].
    + unfold mbyte. rewrite stored_out by lia. exact (Hc x ltac:(lia)).
    + rewrite copied_bytes by lia.
      replace (s0 + k + (x - (d0 + k))) with (s0 + (x - d0)) by lia.
      unfold mbyte. rewrite (Ho (s0 + (x - d0))) by lia. reflexivity.
  - intros x Hx. rewrite stored_out by lia. apply Ho. lia.
Qed.

(* How many bytes are left, as the routine computes it. *)
Lemma cs_left : forall k loc mem, CS k loc mem -> u32 ((u32 (loc 3) - u32 (loc 1)) mod M32) = n - k.
Proof.
  intros k loc mem (Hk & H3 & H1 & _). rewrite H3, H1. unfold u32. rewrite Z.mod_mod by (unfold M32; lia).
  replace (s0 + n - (s0 + k)) with (n - k) by lia. apply Z.mod_small. unfold M32 in *. lia.
Qed.

(* What is said of the memory a run ends with. *)
Definition good (mem : Z -> Z) : Prop :=
  (forall i, 0 <= i < n -> mbyte mem (d0 + i) = mbyte m0 (s0 + i))
  /\ (forall a, ~ (d0 <= a < d0 + n) -> mem a = m0 a).

Lemma cs_good : forall loc mem, CS n loc mem -> good mem.
Proof.
  intros loc mem (_ & _ & _ & _ & Hc & Ho). split; [| exact Ho].
  intros i Hi. rewrite (Hc (d0 + i)) by lia. f_equal. lia.
Qed.

(* ── the loop that copies byte by byte ── *)

Definition bpost (k : Z) (ob : outcome) : Prop :=
  match ob with
  | OBr 0%nat s' => CS (k + 1) (cloc s') (cmem s')
  | OBr (S _) s' => CS n (cloc s') (cmem s')
  | ONext _ => False
  | ORet _ => False
  | _ => True
  end.

Lemma body_ok : forall f loc mem glo ev t ob k,
  run uo bo O f loop_body (mkC loc [] mem glo ev) = (t, ob) -> CS k loc mem -> bpost k ob.
Proof.
  intros f loc mem glo ev t ob k E HC. unfold loop_body in E.
  destruct (seg_end segL1 _ f _ t ob E) as [[-> | ->] | (s1 & f1 & t1 & Hp & Hr)]; try exact I.
  rewrite segL1_steps in Hp. injection Hp as <-.
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
  cbn [run node_run cstk] in Hr.
  pose proof HC as (Hk & H3 & H1 & H0 & Hc & Ho).
  destruct (u32 (loc 1) <? u32 (loc 3)) eqn:Elt.
  - (* bytes are left *)
    change (u32 0 =? 0) with true in Hr. cbv iota in Hr. rewrite with_stk_mk in Hr.
    destruct (run uo bo O f1 _ _) as [t2 o2] eqn:E2 in Hr. injection Hr as _ <-.
    apply Z.ltb_lt in Elt. rewrite H1, H3 in Elt.
    destruct (seg_end segL2 _ f1 _ t2 o2 E2) as [[-> | ->] | (s2 & f2 & t3 & Hp & Hr)]; try exact I.
    rewrite segL2_steps in Hp. injection Hp as <-.
    destruct f2 as [|f2]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
    cbn [run node_run] in Hr. injection Hr as _ <-.
    cbn [bpost cloc cmem]. exact (cs_step k loc mem 1 HC ltac:(lia) ltac:(lia)).
  - (* none is left *)
    change (u32 1 =? 0) with false in Hr. cbv iota in Hr. injection Hr as _ <-.
    apply Z.ltb_ge in Elt. rewrite H1, H3 in Elt.
    cbn [bpost with_stk cloc cmem]. replace n with k by lia. exact HC.
Qed.

Definition lpost (o : outcome) : Prop := forall s', outst o s' -> CS n (cloc s') (cmem s').

Lemma loop_ok : forall f loc mem glo ev tr o k,
  run uo bo O f [NLoop 86 false loop_body] (mkC loc [] mem glo ev) = (tr, o) -> CS k loc mem -> lpost o.
Proof.
  induction f as [|f IH]; intros loc mem glo ev tr o k E HC.
  - cbn [run] in E. injection E as _ <-. intros s' [].
  - destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn & Ho). clear E.
    cbn [node_run cstk] in Hn. rewrite with_stk_mk in Hn.
    destruct (run uo bo O f loop_body _) as [t ob] eqn:Eb in Hn.
    pose proof (body_ok f loc mem glo ev t ob k Eb HC) as Hb.
    destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [bpost] in Hb; try contradiction.
    + (* a branch to the loop *)
      destruct s1 as [loc1 stk1 mem1 glo1 ev1]. rewrite with_stk_mk in Hn.
      destruct (run uo bo O f [NLoop 86 false loop_body] _) as [t' o'] eqn:E' in Hn. injection Hn as _ <-.
      cbn [cloc cmem] in Hb. pose proof (IH loc1 mem1 glo1 ev1 t' o' (k + 1) E' Hb) as Hl.
      destruct Ho as [-> | (s' & -> & [-> | ->])]; [exact Hl | exact Hl | intros s2 []].
    + (* a branch out *)
      cbn [leave] in Hn. injection Hn as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [| discriminate Ex].
      intros s2 Hs2. cbn [outst] in Hs2. subst s2. exact Hb.
    + cbn [leave] in Hn. injection Hn as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [intros s2 [] | discriminate Ex].
    + cbn [leave] in Hn. injection Hn as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [intros s2 [] | discriminate Ex].
Qed.

Lemma block_ok : forall f loc mem glo ev tr o k,
  run uo bo O f [NBlock 84 false [NLoop 86 false loop_body]] (mkC loc [] mem glo ev) = (tr, o) ->
  CS k loc mem -> lpost o.
Proof.
  intros f loc mem glo ev tr o k E HC.
  destruct f as [|f]; [cbn [run] in E; injection E as _ <-; intros s' [] |].
  destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn & Ho). clear E.
  cbn [node_run cstk] in Hn. rewrite with_stk_mk in Hn.
  destruct (run uo bo O f [NLoop 86 false loop_body] _) as [t ol] eqn:El in Hn. injection Hn as _ <-.
  pose proof (loop_ok f loc mem glo ev t ol k El HC) as Hl.
  assert (Hlv : lpost (leave false [] ol)).
  { intros s' Hs'. destruct (leave_state ol s' Hs') as (s1 & H1 & -> & ->). exact (Hl s1 H1). }
  destruct Ho as [-> | (s' & Ex & [-> | ->])]; [exact Hlv | rewrite Ex in Hlv; exact Hlv | intros s2 []].
Qed.

(* A copy of `w` bytes under a test: taken only when `w` bytes are left. *)
Lemma cond_copy : forall f pos seg (w : nat) rest k loc mem glo ev tr o c,
  (forall loc mem glo ev,
     psteps uo bo seg (mkC loc [] mem glo ev)
     = Some (mkC (moved loc (Z.of_nat w)) []
                 (mstore mem (Z.of_nat w) (u32 (loc 0) + 0) (mle mem w (u32 (loc 1) + 0))) glo ev)) ->
  (0 < w)%nat ->
  run uo bo O (S f) (NIf pos false false (plains_of seg) [] :: rest) (mkC loc [c] mem glo ev) = (tr, o) ->
  CS k loc mem ->
  (u32 c <> 0 -> k + Z.of_nat w <= n) ->
  (o = OFuel \/ o = OTrap)
  \/ exists k1 loc1 mem1 t2, CS k1 loc1 mem1 /\ run uo bo O f rest (mkC loc1 [] mem1 glo ev) = (t2, o).
Proof.
  intros f pos seg w rest k loc mem glo ev tr o c Hseg Hw E HC Hc.
  apply run_if in E. destruct E as (tb & ob & Eb & Hrest).
  destruct (u32 c =? 0) eqn:Ec.
  - (* not taken *)
    destruct f as [|f]; cbn [run] in Eb; injection Eb as _ <-.
    + cbn [leave] in Hrest. left. left. exact Hrest.
    + cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
      rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
      right. exists k, loc, mem, t2. split; [exact HC | exact E2].
  - (* taken *)
    apply Z.eqb_neq in Ec.
    destruct (plains_end seg f _ tb ob Eb) as [[-> | ->] | (s' & Hp & ->)].
    + cbn [leave] in Hrest. left. left. exact Hrest.
    + cbn [leave] in Hrest. left. right. exact Hrest.
    + rewrite Hseg in Hp. injection Hp as <-.
      cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
      rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
      right. exists (k + Z.of_nat w), (moved loc (Z.of_nat w)),
        (mstore mem (Z.of_nat w) (u32 (loc 0) + 0) (mle mem w (u32 (loc 1) + 0))), t2.
      split; [exact (cs_step k loc mem w HC Hw (Hc Ec)) | exact E2].
Qed.

(* ── under sixteen bytes ── *)

Lemma small_ok : forall f loc glo ev tr o,
  run uo bo O f small (mkC loc [] m0 glo ev) = (tr, o) ->
  u32 (loc 0) = d0 -> u32 (loc 1) = s0 -> u32 (loc 2) = n -> lpost o.
Proof.
  intros f loc glo ev tr o E H0 H1 H2. unfold small in E.
  destruct (seg_end segA _ f _ tr o E) as [[-> | ->] | (sA & fA & tA & Hp & Hr)]; try (intros s' []).
  rewrite segA_steps in Hp. injection Hp as <-.
  set (locA := upd_loc loc 3 ((u32 (loc 1) + u32 (loc 2)) mod M32)) in *.
  assert (CA : CS 0 locA m0).
  { unfold CS, locA, upd_loc. change (3 =? 3) with true. change (3 =? 1) with false.
    change (3 =? 0) with false. cbv iota. rewrite H0, H1, H2.
    split; [lia |].
    split; [unfold u32; rewrite Z.mod_mod by (unfold M32; lia); apply Z.mod_small; unfold M32 in *; lia |].
    split; [lia |].
    split; [rewrite Z.add_0_r; rewrite <- H0; unfold u32; rewrite Z.mod_mod by (unfold M32; lia); reflexivity |].
    split; [intros x Hx; lia | intros x _; reflexivity]. }
  change ((u32 (loc 1) + u32 (loc 2)) mod M32) with (locA 3) in Hr at 1.
  change (loc 1) with (locA 1) in Hr at 1.
  rewrite (cs_left 0 locA m0 CA) in Hr.
  (* eight bytes, if eight are left *)
  destruct fA as [|fA]; [cbn [run] in Hr; injection Hr as _ <-; intros s' [] |].
  assert (P8 : u32 (if n - 0 <? 8 then 0 else 1) <> 0 -> 0 + Z.of_nat 8 <= n).
  { intro Hc. destruct (n - 0 <? 8) eqn:E8; [exfalso; apply Hc; reflexivity | apply Z.ltb_ge in E8; lia]. }
  destruct (cond_copy fA 22%nat seg8 8 _ 0 locA m0 glo ev tA o _ seg8_steps ltac:(lia) Hr CA P8) as
    [[-> | ->] | (k1 & loc1 & mem1 & t2 & C1 & E1)]; try (intros s' []).
  (* four bytes, if four are left *)
  destruct (seg_end segB _ fA _ t2 o E1) as [[-> | ->] | (sB & fB & tB & Hp & Hr2)]; try (intros s' []).
  rewrite segB_steps in Hp. injection Hp as <-.
  rewrite (cs_left k1 loc1 mem1 C1) in Hr2.
  destruct fB as [|fB]; [cbn [run] in Hr2; injection Hr2 as _ <-; intros s' [] |].
  assert (P4 : u32 (if n - k1 <? 4 then 0 else 1) <> 0 -> k1 + Z.of_nat 4 <= n).
  { intro Hc. destruct (n - k1 <? 4) eqn:E4; [exfalso; apply Hc; reflexivity | apply Z.ltb_ge in E4; lia]. }
  destruct (cond_copy fB 57%nat seg4 4 _ k1 loc1 mem1 glo ev tB o _ seg4_steps ltac:(lia) Hr2 C1 P4) as
    [[-> | ->] | (k2 & loc2 & mem2 & t3 & C2 & E3)]; try (intros s' []).
  (* the rest, byte by byte *)
  exact (block_ok fB loc2 mem2 glo ev t3 o k2 E3 C2).
Qed.

(* In EVERY run of the routine that ends in a state, from a state whose first
   three locals name two ranges of `n` bytes that lie in the address space
   and do not overlap: the destination's bytes are the source's, and every
   other byte of memory is as it was. *)
Theorem copy_ends : forall f s tr o,
  run uo bo O f copy_tree s = (tr, o) ->
  cstk s = [] -> u32 (cloc s 0) = d0 -> u32 (cloc s 1) = s0 -> u32 (cloc s 2) = n -> cmem s = m0 ->
  forall s', outst o s' -> good (cmem s').
Proof.
  intros f [loc stk mem glo ev] tr o E Hs H0 H1 H2 Hm. cbn [cstk cloc cmem] in Hs, H0, H1, H2, Hm.
  subst stk mem. unfold copy_tree in E.
  destruct (seg_end segH _ f _ tr o E) as [[-> | ->] | (sH & fH & tH & Hp & Hr)]; try (intros s' []).
  rewrite segH_steps in Hp. injection Hp as <-.
  destruct fH as [|fH]; [cbn [run] in Hr; injection Hr as _ <-; intros s' [] |].
  apply run_if in Hr. destruct Hr as (tb & ob & Eb & Hrest).
  rewrite H2 in Eb. change (u32 16) with 16 in Eb.
  intros s' Hs'. pose proof (end_nil fH (leave false [] ob) o Hrest s' Hs') as Hlv.
  destruct (leave_state ob s' Hlv) as (s1 & Hs1 & _ & ->).
  destruct (n <? 16) eqn:E16.
  - (* under sixteen *)
    change (u32 1 =? 0) with false in Eb. cbv iota in Eb.
    exact (cs_good (cloc s1) (cmem s1) (small_ok fH loc glo ev tb ob Eb H0 H1 H2 s1 Hs1)).
  - (* sixteen or more: one memory.copy *)
    change (u32 0 =? 0) with true in Eb. cbv iota in Eb.
    destruct (plains_end segE fH _ tb ob Eb) as [[-> | ->] | (sE & Hp & ->)]; [destruct Hs1 | destruct Hs1 |].
    rewrite segE_steps in Hp. injection Hp as <-. cbn [outst] in Hs1. subst s1. cbn [cmem].
    rewrite H0, H1, H2. unfold good, mbyte, mcopy. split.
    + intros i Hi.
      replace ((d0 <=? d0 + i) && (d0 + i <? d0 + n)) with true
        by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
      replace (s0 + (d0 + i - d0)) with (s0 + i) by lia. reflexivity.
    + intros a Ha.
      replace ((d0 <=? a) && (a <? d0 + n)) with false; [reflexivity |].
      symmetry. apply andb_false_iff.
      destruct (Z.leb_spec d0 a) as [H | H]; [right; apply Z.ltb_ge; lia | left; reflexivity].
Qed.

End Copy.

Print Assumptions copy_ends.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine: the tree the kernel reads from
   the module's own bytes for that index is `copy_tree`. *)
Definition module_copies (wasm : list Z) (f : Z) : Prop := module_tree wasm f = Some copy_tree.

(* Of such a function: in every run of its tree that ends in a state, from a
   state with an empty stack whose first three locals name two ranges that
   lie in the address space (the source's ending below its top) and do not
   overlap: the destination's bytes are the source's as they were, and every
   other byte of memory is as it was. *)
Theorem module_copy_ends : forall wasm f,
  module_copies wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    cstk s = [] ->
    u32 (cloc s 0) + u32 (cloc s 2) <= M32 ->
    u32 (cloc s 1) + u32 (cloc s 2) < M32 ->
    (u32 (cloc s 0) + u32 (cloc s 2) <= u32 (cloc s 1) \/ u32 (cloc s 1) + u32 (cloc s 2) <= u32 (cloc s 0)) ->
    forall s', outst o s' ->
      good (cmem s) (u32 (cloc s 0)) (u32 (cloc s 1)) (u32 (cloc s 2)) (cmem s').
Proof.
  intros wasm f Ht tree Ht' uo bo O fuel s tr o E Hs Hd Hsr Hap s' Hs'.
  unfold module_copies in Ht. rewrite Ht in Ht'. injection Ht' as <-.
  pose proof (Z.mod_pos_bound (cloc s 0) M32 ltac:(unfold M32; lia)) as B0.
  pose proof (Z.mod_pos_bound (cloc s 1) M32 ltac:(unfold M32; lia)) as B1.
  pose proof (Z.mod_pos_bound (cloc s 2) M32 ltac:(unfold M32; lia)) as B2.
  fold (u32 (cloc s 0)) in B0. fold (u32 (cloc s 1)) in B1. fold (u32 (cloc s 2)) in B2.
  exact (copy_ends uo bo O (cmem s) (u32 (cloc s 0)) (u32 (cloc s 1)) (u32 (cloc s 2))
           ltac:(lia) Hap fuel s tr o E Hs eq_refl eq_refl eq_refl eq_refl s' Hs').
Qed.

(* Which of the listed functions of a module are the routine: the module's
   trees are made once, and each is compared with `copy_tree`. *)
Definition copies_all (wasm : list Z) (fs : list Z) : list (Z * bool) :=
  let MT := module_trees wasm in
  map (fun f => (f, match tab MT f with Some t => tree_eqb t copy_tree | None => false end)) fs.

Theorem copies_all_sound : forall wasm fs f,
  In (f, true) (copies_all wasm fs) -> module_copies wasm f.
Proof.
  intros wasm fs f H. unfold copies_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as (f' & E & _). injection E as -> E.
  destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E].
  apply tree_eqb_eq in E. subst t.
  exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
Qed.

Print Assumptions module_copy_ends.
Print Assumptions copies_all_sound.
