(* Probe, not a gate: the routine that writes a 64-bit number in decimal, its
   BODY proved on the reference run.

   As the other proofs/GuardPart*.v: the routine is the tree GuardFunction.v's
   `module_tree` reads from a module's own bytes, and the theorem is about
   GuardWasmRef.v's `run` of that tree.

   The routine: `(n : i64) -> len`. It writes the digits of `n` backwards from
   address 47 down, one byte a round, dividing by ten until nothing is left,
   then a `-` in front when `n` is below 0, and returns how many bytes it
   wrote: the text is the `len` bytes that end at address 48.

     `itoa_tree`   the tree, as the kernel reads it from a module (it holds no
                   constant that differs between modules)
     `itoa_ends`   in EVERY run of it that ends in a state -- any fuel, any
                   meaning of the remainder instruction -- the run ends at its
                   end with ONE value `len`, 1 <= len <= 20, and every byte of
                   memory outside the `len` bytes that end at address 48 is as
                   it was. So the routine writes inside the twenty bytes from
                   28 to 47 and nowhere else, whatever number it is given.

     `itoa_digits` under ONE hypothesis -- the remainder instruction (129,
                   which the reference run gives no meaning to and asks `bo`
                   for) is the signed remainder -- the bytes are the text of
                   the number: `nd` digits that end at address 48, the digit
                   `k` places from the right being that of
                   (|n| / 10^k) mod 10, no 0 in front unless the number is 0,
                   a `-` in front of them when the number is below 0, and the
                   value left is how many bytes that is.

   What it does NOT say. That the run ends (the theorem's bound on the rounds
   is about runs that end; it does bound them: a nineteenth division by ten
   leaves 0). WHICH digits are written when the remainder instruction is
   anything else: `itoa_ends` speaks of the bytes' PLACES whatever it is, and
   `itoa_digits` of their values under the hypothesis, which is a premise
   about the reference run's oracle and not something a module's bytes show. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat GuardPartStrEq.
Import ListNotations.
Open Scope Z_scope.

(* ══ A SIGNED 64-BIT NUMBER, DIVIDED BY TEN ════════════════════════════ *)

Lemma s64_range : forall v, - H63 <= s64 v < H63.
Proof.
  intro v. unfold s64. pose proof (Z.mod_pos_bound (v mod M64 + H63) M64 ltac:(unfold M64; lia)) as B.
  unfold M64, H63 in *. lia.
Qed.

Lemma s64_of_mod : forall q, - H63 <= q < H63 -> s64 (q mod M64) = q.
Proof.
  intros q H. unfold s64. rewrite Z.mod_mod by (unfold M64; lia).
  rewrite Z.add_mod_idemp_l by (unfold M64; lia).
  rewrite Z.mod_small by (unfold M64, H63 in *; lia). lia.
Qed.

Lemma quot10 : forall a, Z.abs (Z.quot a 10) * 10 <= Z.abs a.
Proof.
  intro a. destruct (Z.le_gt_cases 0 a) as [H | H].
  - rewrite Z.quot_div_nonneg by lia.
    pose proof (Z.div_pos a 10 H ltac:(lia)) as P. pose proof (Z.mul_div_le a 10 ltac:(lia)) as M.
    rewrite !Z.abs_eq by lia. lia.
  - replace a with (- (- a)) by lia. rewrite Z.quot_opp_l by lia.
    rewrite Z.quot_div_nonneg by lia.
    pose proof (Z.div_pos (- a) 10 ltac:(lia) ltac:(lia)) as P.
    pose proof (Z.mul_div_le (- a) 10 ltac:(lia)) as M.
    rewrite !Z.abs_opp. rewrite !Z.abs_eq by lia. lia.
Qed.

Section Itoa.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition segH : list (nat * plain) :=
  [(0%nat, QConst 48); (2%nat, QSet 1); (4%nat, QGet 0); (6%nat, QConst 0); (8%nat, QBin 83);
   (9%nat, QSet 3); (11%nat, QGet 3)].
Definition segN : list (nat * plain) := [(15%nat, QGet 0); (17%nat, QSet 2)].
Definition segP : list (nat * plain) :=
  [(20%nat, QConst 0); (22%nat, QGet 0); (24%nat, QBin 125); (25%nat, QSet 2)].
Definition segL : list (nat * plain) :=
  [(30%nat, QGet 1); (32%nat, QConst 1); (34%nat, QBin 107); (35%nat, QSet 1);
   (37%nat, QGet 1); (39%nat, QConst 48); (41%nat, QConst 0); (43%nat, QGet 2); (45%nat, QConst 10);
   (47%nat, QBin 129); (48%nat, QBin 125); (49%nat, QBin 124); (50%nat, QUn 167); (51%nat, QStore 58 0);
   (54%nat, QGet 2); (56%nat, QConst 10); (58%nat, QBin 127); (59%nat, QSet 2);
   (61%nat, QGet 2); (63%nat, QConst 0); (65%nat, QBin 82)].
Definition segM : list (nat * plain) := [(69%nat, QGet 3)].
Definition segS : list (nat * plain) :=
  [(73%nat, QGet 1); (75%nat, QConst 1); (77%nat, QBin 107); (78%nat, QSet 1);
   (80%nat, QGet 1); (82%nat, QConst 45); (84%nat, QStore 58 0)].
Definition segE : list (nat * plain) := [(88%nat, QConst 48); (90%nat, QGet 1); (92%nat, QBin 107)].

Definition loop_body : list node := plains_of segL ++ [NBrIf 66 0].

Definition after_loop : list node :=
  plains_of segM ++ NIf 71 false false (plains_of segS) [] :: plains_of segE.

Definition itoa_tree : list node :=
  plains_of segH ++ NIf 13 false true (plains_of segN) (plains_of segP)
    :: NLoop 28 false loop_body :: after_loop.

(* ── what the segments do to a state ── *)

(* Is the number below 0, as the routine asks it. *)
Definition below (loc : Z -> Z) : Z := if s64 (loc 0) <? 0 then 1 else 0.

Lemma segH_steps : forall loc mem glo ev,
  psteps uo bo segH (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc (upd_loc loc 1 48) 3 (below loc)) [below loc] mem glo ev).
Proof. reflexivity. Qed.

Lemma segN_steps : forall loc mem glo ev,
  psteps uo bo segN (mkC loc [] mem glo ev) = Some (mkC (upd_loc loc 2 (loc 0)) [] mem glo ev).
Proof. reflexivity. Qed.

Lemma segP_steps : forall loc mem glo ev,
  exists v, psteps uo bo segP (mkC loc [] mem glo ev) = Some (mkC (upd_loc loc 2 v) [] mem glo ev).
Proof. intros. eexists. reflexivity. Qed.

(* A round: the place moved down by one, a byte stored there, the number
   divided by ten, and whether anything is left. *)
Lemma segL_steps : forall loc mem glo ev,
  exists val,
    psteps uo bo segL (mkC loc [] mem glo ev)
    = Some (mkC (upd_loc (upd_loc loc 1 ((u32 (loc 1) - 1) mod M32)) 2 (Z.quot (s64 (loc 2)) 10 mod M64))
                [if u64 (Z.quot (s64 (loc 2)) 10 mod M64) =? 0 then 0 else 1]
                (mstore mem 1 (u32 ((u32 (loc 1) - 1) mod M32) + 0) val) glo ev).
Proof. intros. eexists. reflexivity. Qed.

Lemma segM_steps : forall loc mem glo ev,
  psteps uo bo segM (mkC loc [] mem glo ev) = Some (mkC loc [loc 3] mem glo ev).
Proof. reflexivity. Qed.

Lemma segS_steps : forall loc mem glo ev,
  psteps uo bo segS (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 1 ((u32 (loc 1) - 1) mod M32)) []
              (mstore mem 1 (u32 ((u32 (loc 1) - 1) mod M32) + 0) 45) glo ev).
Proof. reflexivity. Qed.

Lemma segE_steps : forall loc mem glo ev,
  psteps uo bo segE (mkC loc [] mem glo ev)
  = Some (mkC loc [(48 - u32 (loc 1)) mod M32] mem glo ev).
Proof. reflexivity. Qed.

(* ── the rounds ── *)

(* The memory the routine was entered with. *)
Variable m0 : Z -> Z.

(* `k` bytes are written: the place, what is left of the number, and every
   byte outside those `k` as it was. *)
Definition INV (k : Z) (loc mem : Z -> Z) : Prop :=
  u32 (loc 1) = 48 - k /\ 0 <= k <= 18 /\ Z.abs (s64 (loc 2)) * 10 ^ k <= H63
  /\ (forall y, ~ (48 - k <= y < 48) -> mem y = m0 y).

(* The loop is over: between one and nineteen bytes. *)
Definition DONE (k : Z) (loc mem : Z -> Z) : Prop :=
  u32 (loc 1) = 48 - k /\ 1 <= k <= 19 /\ (forall y, ~ (48 - k <= y < 48) -> mem y = m0 y).

Lemma ten19 : H63 < 10 ^ 19.
Proof. reflexivity. Qed.

Definition bpost (k : Z) (f3 : Z) (ob : outcome) : Prop :=
  match ob with
  | OBr 0%nat s' => INV (k + 1) (cloc s') (cmem s') /\ cloc s' 3 = f3
  | ONext s' => cstk s' = [] /\ DONE (k + 1) (cloc s') (cmem s') /\ cloc s' 3 = f3
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma body_ok : forall f loc mem glo ev t ob k,
  run uo bo O f loop_body (mkC loc [] mem glo ev) = (t, ob) -> INV k loc mem -> bpost k (loc 3) ob.
Proof.
  intros f loc mem glo ev t ob k E (H1 & Hk & Hv & Hm). unfold loop_body in E.
  destruct (seg_end uo bo O segL _ f _ t ob E) as [[-> | ->] | (s1 & f1 & t1 & Hp & Hr)]; try exact I.
  destruct (segL_steps loc mem glo ev) as [val Hs]. rewrite Hs in Hp. got Hp.
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
  cbn [run node_run cstk] in Hr.
  set (q := Z.quot (s64 (loc 2)) 10) in *.
  pose proof (quot10 (s64 (loc 2))) as Hq. fold q in Hq.
  pose proof (s64_range (loc 2)) as Hr2.
  assert (Hqr : - H63 <= q < H63) by (unfold H63 in *; lia).
  assert (E1 : u32 ((u32 (loc 1) - 1) mod M32) = 48 - (k + 1)).
  { rewrite H1. rewrite Z.mod_small by (unfold M32; lia). rewrite u32_small by (unfold M32; lia). lia. }
  assert (Hmem : forall y, ~ (48 - (k + 1) <= y < 48) ->
                 mstore mem 1 (u32 ((u32 (loc 1) - 1) mod M32) + 0) val y = m0 y).
  { intros y Hy. rewrite E1, Z.add_0_r. rewrite stored_out by lia. apply Hm. lia. }
  destruct (u64 (q mod M64) =? 0) eqn:Ez.
  - (* nothing is left *)
    change (u32 0 =? 0) with true in Hr. cbv iota in Hr.
    destruct f1 as [|f1]; cbn [run] in Hr; injection Hr as _ <-; [exact I |].
    cbn [bpost with_stk cstk cloc cmem]. split; [reflexivity |]. split; [| reflexivity].
    split; [| split; [lia | exact Hmem]].
    unfold upd_loc. change (2 =? 1) with false. change (1 =? 1) with true. cbv iota. exact E1.
  - (* something is left: again *)
    change (u32 1 =? 0) with false in Hr. cbv iota in Hr. injection Hr as _ <-.
    cbn [bpost with_stk cloc cmem]. split; [| reflexivity].
    apply Z.eqb_neq in Ez. unfold u64 in Ez. rewrite Z.mod_mod in Ez by (unfold M64; lia).
    assert (Hq0 : q <> 0) by (intro Hc; apply Ez; rewrite Hc; reflexivity).
    assert (Hs64 : s64 (q mod M64) = q) by (apply s64_of_mod; exact Hqr).
    assert (Hpow : Z.abs q * 10 ^ (k + 1) <= H63).
    { rewrite Z.pow_add_r by lia. change (10 ^ 1) with 10.
      assert (0 <= 10 ^ k) by (apply Z.pow_nonneg; lia). nia. }
    assert (Hk1 : k + 1 <= 18).
    { destruct (Z.le_gt_cases (k + 1) 18) as [Hle | Hgt]; [exact Hle | exfalso].
      assert (10 ^ 19 <= 10 ^ (k + 1)) by (apply Z.pow_le_mono_r; lia).
      pose proof ten19. assert (1 <= Z.abs q) by lia.
      assert (0 <= 10 ^ (k + 1)) by (apply Z.pow_nonneg; lia). nia. }
    unfold INV, upd_loc. change (2 =? 1) with false. change (1 =? 1) with true. change (2 =? 2) with true.
    cbv iota. rewrite Hs64.
    split; [exact E1 |]. split; [lia |]. split; [exact Hpow | exact Hmem].
Qed.

Definition lpost (f3 : Z) (o : outcome) : Prop :=
  match o with
  | ONext s' => cstk s' = [] /\ (exists k, DONE k (cloc s') (cmem s')) /\ cloc s' 3 = f3
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma loop_ok : forall f loc mem glo ev tr o k,
  run uo bo O f [NLoop 28 false loop_body] (mkC loc [] mem glo ev) = (tr, o) -> INV k loc mem ->
  lpost (loc 3) o.
Proof.
  induction f as [|f IH]; intros loc mem glo ev tr o k E HI.
  - cbn [run] in E. injection E as _ <-. exact I.
  - destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn1 & Ho). clear E.
    cbn [node_run cstk] in Hn1. rewrite with_stk_mk in Hn1.
    destruct (run uo bo O f loop_body _) as [t ob] eqn:Eb in Hn1.
    pose proof (body_ok f loc mem glo ev t ob k Eb HI) as Hb0.
    destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [bpost] in Hb0; try contradiction.
    + (* the loop's end *)
      destruct Hb0 as (Hstk & HD & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1].
      cbn [cstk cloc cmem] in Hstk, HD, H3. subst stk1.
      cbn [leave] in Hn1. unfold leave_at in Hn1. cbn [arity Nat.leb cstk firstn app] in Hn1.
      rewrite with_stk_mk in Hn1. injection Hn1 as _ <-.
      assert (G : lpost (loc 3) (ONext (mkC loc1 [] mem1 glo1 ev1))).
      { cbn [lpost cstk cloc cmem]. split; [reflexivity |]. split; [exists (k + 1); exact HD | exact H3]. }
      destruct Ho as [-> | (s' & Ex & [-> | ->])]; [exact G | injection Ex as <-; exact G | exact I].
    + (* a branch to the loop *)
      destruct Hb0 as (HI' & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cloc cmem] in HI', H3.
      rewrite with_stk_mk in Hn1.
      destruct (run uo bo O f [NLoop 28 false loop_body] _) as [t' o'] eqn:E' in Hn1. injection Hn1 as _ <-.
      pose proof (IH loc1 mem1 glo1 ev1 t' o' (k + 1) E' HI') as Hl. rewrite H3 in Hl.
      destruct Ho as [-> | (s' & -> & [-> | ->])]; [exact Hl | exact Hl | exact I].
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
Qed.

Lemma loop_node : forall f loc mem glo ev t o1 k,
  node_run uo bo O (run uo bo O f) (NLoop 28 false loop_body) (mkC loc [] mem glo ev) = (t, o1) ->
  INV k loc mem -> lpost (loc 3) o1.
Proof.
  intros f loc mem glo ev t o1 k E HI. cbn [node_run cstk] in E. rewrite with_stk_mk in E.
  destruct (run uo bo O f loop_body _) as [t' ob] eqn:Eb in E.
  pose proof (body_ok f loc mem glo ev t' ob k Eb HI) as Hb0.
  destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [bpost] in Hb0; try contradiction.
  - destruct Hb0 as (Hstk & HD & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1].
    cbn [cstk cloc cmem] in Hstk, HD, H3. subst stk1.
    cbn [leave] in E. unfold leave_at in E. cbn [arity Nat.leb cstk firstn app] in E.
    rewrite with_stk_mk in E. injection E as _ <-.
    cbn [lpost cstk cloc cmem]. split; [reflexivity |]. split; [exists (k + 1); exact HD | exact H3].
  - destruct Hb0 as (HI' & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cloc cmem] in HI', H3.
    rewrite with_stk_mk in E.
    destruct (run uo bo O f [NLoop 28 false loop_body] _) as [t2 o2] eqn:E2 in E. injection E as _ <-.
    pose proof (loop_ok f loc1 mem1 glo1 ev1 t2 o2 (k + 1) E2 HI') as Hl. rewrite H3 in Hl. exact Hl.
  - cbn [leave] in E. injection E as _ <-. exact I.
  - cbn [leave] in E. injection E as _ <-. exact I.
Qed.

(* What is said of a run's end: one value `len` between 1 and 20, and every
   byte outside the `len` that end at 48 as it was. *)
Definition wrote (o : outcome) : Prop :=
  match o with
  | ONext s' => exists len, cstk s' = [len] /\ 1 <= len <= 20
                            /\ (forall y, ~ (48 - len <= y < 48) -> cmem s' y = m0 y)
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

(* After the loop: the sign, and the length. *)
Lemma after_ok : forall f loc mem glo ev tr o k,
  run uo bo O f after_loop (mkC loc [] mem glo ev) = (tr, o) -> DONE k loc mem -> wrote o.
Proof.
  intros f loc mem glo ev tr o k E (H1 & Hk & Hm). unfold after_loop in E.
  destruct (seg_end uo bo O segM _ f _ tr o E) as [[-> | ->] | (sM & fM & tM & Hp & E1)]; try exact I.
  rewrite segM_steps in Hp. got Hp.
  destruct fM as [|fM]; [cbn [run] in E1; injection E1 as _ <-; exact I |].
  apply (run_if uo bo O) in E1. destruct E1 as (tb & ob & Eb & Hrest).
  destruct (u32 (loc 3) =? 0) eqn:E3.
  - (* no sign *)
    destruct fM as [|fM]; cbn [run] in Eb; injection Eb as _ <-; cbn [leave] in Hrest; [subst o; exact I |].
    unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest. rewrite with_stk_mk in Hrest.
    destruct Hrest as (t2 & E2).
    destruct (plains_end uo bo O segE _ _ t2 o E2) as [[-> | ->] | (sE & Hp & ->)]; try exact I.
    rewrite segE_steps in Hp. got Hp. cbn [wrote cstk cmem]. rewrite H1.
    exists k. split; [f_equal; replace (48 - (48 - k)) with k by lia; apply Z.mod_small; unfold M32; lia |].
    split; [lia | exact Hm].
  - (* the sign, one byte further down *)
    destruct (plains_end uo bo O segS _ _ tb ob Eb) as [[-> | ->] | (sS & Hp & ->)];
      [cbn [leave] in Hrest; subst o; exact I | cbn [leave] in Hrest; subst o; exact I |].
    rewrite segS_steps in Hp. got Hp.
    cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
    rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
    destruct (plains_end uo bo O segE _ _ t2 o E2) as [[-> | ->] | (sE & Hp & ->)]; try exact I.
    rewrite segE_steps in Hp. got Hp. cbn [wrote cstk cmem].
    assert (E1' : u32 ((u32 (loc 1) - 1) mod M32) = 48 - (k + 1)).
    { rewrite H1. rewrite Z.mod_small by (unfold M32; lia). rewrite u32_small by (unfold M32; lia). lia. }
    exists (k + 1). split; [| split; [lia |]].
    + f_equal. unfold upd_loc. change (1 =? 1) with true. cbv iota. rewrite E1'.
      replace (48 - (48 - (k + 1))) with (k + 1) by lia. apply Z.mod_small. unfold M32. lia.
    + intros y Hy. rewrite E1', Z.add_0_r. rewrite stored_out by lia. apply Hm. lia.
Qed.

End Itoa.

Theorem itoa_ends : forall uo bo O f s tr o,
  run uo bo O f itoa_tree s = (tr, o) ->
  cstk s = [] ->
  forall s', outst o s' ->
    o = ONext s'
    /\ exists len, cstk s' = [len] /\ 1 <= len <= 20
                   /\ (forall y, ~ (48 - len <= y < 48) -> cmem s' y = cmem s y).
Proof.
  intros uo bo O f [loc stk mem glo ev] tr o E Hs s' Hs'. cbn [cstk cmem] in *. subst stk.
  assert (W : wrote mem o).
  { unfold itoa_tree in E.
    destruct (seg_end uo bo O segH _ f _ tr o E) as [[-> | ->] | (sH & fH & tH & Hp & E1)]; try exact I.
    rewrite segH_steps in Hp. got Hp.
    set (lH := upd_loc (upd_loc loc 1 48) 3 (below loc)) in *.
    destruct fH as [|fH]; [cbn [run] in E1; injection E1 as _ <-; exact I |].
    apply (run_if uo bo O) in E1. destruct E1 as (tb & ob & Eb & Hrest).
    (* either way: local 2 is set, and nothing else *)
    assert (Hset : (ob = OFuel \/ ob = OTrap) \/ exists v, ob = ONext (mkC (upd_loc lH 2 v) [] mem glo ev)).
    { destruct (u32 (below loc) =? 0).
      - destruct (plains_end uo bo O segP _ _ tb ob Eb) as [Hx | (sP & Hp & ->)]; [left; exact Hx |].
        destruct (segP_steps uo bo lH mem glo ev) as [v Hv]. rewrite Hv in Hp. got Hp.
        right. exists v. reflexivity.
      - destruct (plains_end uo bo O segN _ _ tb ob Eb) as [Hx | (sN & Hp & ->)]; [left; exact Hx |].
        rewrite segN_steps in Hp. got Hp. right. eexists. reflexivity. }
    destruct Hset as [[-> | ->] | (v & ->)]; [cbn [leave] in Hrest; subst o; exact I
                                             | cbn [leave] in Hrest; subst o; exact I |].
    cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
    rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
    set (l2 := upd_loc lH 2 v) in *.
    assert (HI : INV mem 0 l2 mem).
    { unfold INV. change (l2 1) with 48. change (u32 48) with 48.
      pose proof (s64_range (l2 2)) as R. change (10 ^ 0) with 1.
      split; [reflexivity |]. split; [lia |]. split; [unfold H63 in *; lia | intros y _; reflexivity]. }
    destruct fH as [|fH]; [cbn [run] in E2; injection E2 as _ <-; exact I |].
    destruct (run_cons uo bo O fH _ _ _ t2 o E2) as (t3 & o3 & Hn3 & Hgo).
    pose proof (loop_node uo bo O mem fH l2 mem glo ev t3 o3 0 Hn3 HI) as Hl.
    destruct o3 as [s3 | l s3 | s3 | |]; cbn [lpost] in Hl; try contradiction.
    - destruct Hl as (Hstk & (k & HD) & _). destruct Hgo as (t4 & E4).
      destruct s3 as [loc3 stk3 mem3 glo3 ev3]. cbn [cstk cloc cmem] in Hstk, HD. subst stk3.
      exact (after_ok uo bo O mem fH loc3 mem3 glo3 ev3 t4 o k E4 HD).
    - subst o. exact I.
    - subst o. exact I. }
  destruct o as [s1 | l s1 | s1 | |]; cbn [wrote] in W; try contradiction.
  cbn [outst] in Hs'. subst s1. split; [reflexivity | exact W].
Qed.

Print Assumptions itoa_ends.

(* ══ WHICH DIGITS, GIVEN WHAT THE REMAINDER INSTRUCTION IS ══════════════ *)

(* The reference run gives `i64.rem_s` (129) no meaning: it asks `bo`. Under
   the ONE hypothesis that `bo 129` is the signed remainder, the bytes are the
   decimal digits of the number's absolute value. The routine works on minus
   the absolute value (so that the least number has one), a digit a round. *)

Lemma s64_neg : forall v, 0 <= s64 v -> s64 ((u64 0 - u64 v) mod M64) = - s64 v.
Proof.
  intros v H. change (u64 0) with 0. unfold u64.
  assert (E : v mod M64 = s64 v).
  { unfold s64 in *. pose proof (Z.mod_pos_bound v M64 ltac:(unfold M64; lia)) as B.
    destruct (Z.lt_ge_cases (v mod M64) H63) as [L | G].
    - rewrite (Z.mod_small (v mod M64 + H63) M64) by (unfold M64, H63 in *; lia). lia.
    - exfalso. replace (v mod M64 + H63) with ((v mod M64 + H63 - M64) + 1 * M64) in H by lia.
      rewrite Z_mod_plus_full in H. rewrite (Z.mod_small (v mod M64 + H63 - M64) M64) in H by (unfold M64, H63 in *; lia).
      unfold M64, H63 in *. lia. }
  rewrite E. rewrite Z.sub_0_l. apply s64_of_mod. pose proof (s64_range v). unfold H63 in *. lia.
Qed.

Lemma quot_neg : forall a, 0 <= a -> Z.quot (- a) 10 = - (a / 10).
Proof. intros a Ha. rewrite Z.quot_opp_l by lia. rewrite Z.quot_div_nonneg by lia. reflexivity. Qed.

Lemma stored_at : forall m d v, 0 <= v < 256 -> mstore m 1 d v d = v.
Proof.
  intros m d v Hv. unfold mstore. rewrite Z.leb_refl.
  replace (d <? d + 1) with true by (symmetry; apply Z.ltb_lt; lia).
  cbn [andb]. rewrite Z.sub_diag. change (256 ^ 0) with 1. rewrite Z.div_1_r. apply Z.mod_small. exact Hv.
Qed.

Section Digits.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Hypothesis rem_is : forall a b, u64 (bo 129 a b) = u64 (Z.rem (s64 a) (s64 b)).

(* The number's absolute value. *)
Variable A : Z.
Hypothesis A_range : 0 <= A <= H63.

(* The character of the digit `k` places from the right. *)
Definition digit (k : Z) : Z := 48 + (A / 10 ^ k) mod 10.

Lemma div_pow_step : forall k, 0 <= k -> A / 10 ^ k / 10 = A / 10 ^ (k + 1).
Proof.
  intros k Hk. rewrite Z.pow_add_r by lia. change (10 ^ 1) with 10.
  assert (0 < 10 ^ k) by (apply Z.pow_pos_nonneg; lia).
  rewrite Z.div_div by lia. reflexivity.
Qed.

Lemma div_pow_range : forall k, 0 <= k -> 0 <= A / 10 ^ k <= A.
Proof.
  intros k Hk. assert (0 < 10 ^ k) by (apply Z.pow_pos_nonneg; lia). split.
  - apply Z.div_pos; lia.
  - apply Z.div_le_upper_bound; [lia | nia].
Qed.

Lemma few_rounds : forall k, 0 <= k -> A / 10 ^ k <> 0 -> k <= 18.
Proof.
  intros k Hk Hn. destruct (Z.le_gt_cases k 18) as [H | H]; [exact H | exfalso; apply Hn].
  apply Z.div_small. split; [lia |].
  assert (10 ^ 19 <= 10 ^ k) by (apply Z.pow_le_mono_r; lia). pose proof ten19. lia.
Qed.

(* The byte a round stores. *)
Definition round_byte (x : Z) : Z :=
  u64 ((u64 48 + u64 ((u64 0 - u64 (bo 129 x 10)) mod M64)) mod M64) mod M32.

Lemma segL_val : forall loc mem glo ev,
  psteps uo bo segL (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc (upd_loc loc 1 ((u32 (loc 1) - 1) mod M32)) 2 (Z.quot (s64 (loc 2)) 10 mod M64))
              [if u64 (Z.quot (s64 (loc 2)) 10 mod M64) =? 0 then 0 else 1]
              (mstore mem 1 (u32 ((u32 (loc 1) - 1) mod M32) + 0) (round_byte (loc 2))) glo ev).
Proof. reflexivity. Qed.

Lemma segP_val : forall loc mem glo ev,
  psteps uo bo segP (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 2 ((u64 0 - u64 (loc 0)) mod M64)) [] mem glo ev).
Proof. reflexivity. Qed.

Lemma round_byte_is : forall x a, 0 <= a -> s64 x = - a -> round_byte x = 48 + a mod 10.
Proof.
  intros x a Ha Hx. unfold round_byte.
  pose proof (Z.mod_pos_bound a 10 ltac:(lia)) as Hd.
  assert (Hr : u64 (bo 129 x 10) = (- (a mod 10)) mod M64).
  { rewrite rem_is. rewrite Hx. change (s64 10) with 10.
    rewrite Z.rem_opp_l by lia. rewrite Z.rem_mod_nonneg by lia. reflexivity. }
  rewrite Hr. change (u64 0) with 0. change (u64 48) with 48.
  rewrite Zminus_mod_idemp_r. replace (0 - - (a mod 10)) with (a mod 10) by lia.
  unfold u64.
  rewrite (Z.mod_small (a mod 10) M64) by (unfold M64; lia).
  rewrite (Z.mod_small (a mod 10) M64) by (unfold M64; lia).
  rewrite (Z.mod_small (48 + a mod 10) M64) by (unfold M64; lia).
  rewrite (Z.mod_small (48 + a mod 10) M64) by (unfold M64; lia).
  apply Z.mod_small. unfold M32. lia.
Qed.

(* `k` digits are written: the place, minus what is left of the absolute
   value, and the digits so far. *)
Definition DINV (k : Z) (loc mem : Z -> Z) : Prop :=
  u32 (loc 1) = 48 - k /\ 0 <= k <= 18 /\ s64 (loc 2) = - (A / 10 ^ k)
  /\ (k = 0 \/ A / 10 ^ k <> 0)
  /\ (forall j, 0 <= j < k -> mem (47 - j) = digit j).

(* The loop is over: every digit, and no zero in front of them. *)
Definition DDONE (k : Z) (loc mem : Z -> Z) : Prop :=
  u32 (loc 1) = 48 - k /\ 1 <= k <= 19 /\ A / 10 ^ k = 0 /\ (1 < k -> A / 10 ^ (k - 1) <> 0)
  /\ (forall j, 0 <= j < k -> mem (47 - j) = digit j).

Definition dbpost (k : Z) (f3 : Z) (ob : outcome) : Prop :=
  match ob with
  | OBr 0%nat s' => DINV (k + 1) (cloc s') (cmem s') /\ cloc s' 3 = f3
  | ONext s' => cstk s' = [] /\ DDONE (k + 1) (cloc s') (cmem s') /\ cloc s' 3 = f3
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma dbody_ok : forall f loc mem glo ev t ob k,
  run uo bo O f loop_body (mkC loc [] mem glo ev) = (t, ob) -> DINV k loc mem -> dbpost k (loc 3) ob.
Proof.
  intros f loc mem glo ev t ob k E (H1 & Hk & H2 & Hnz & Hd). unfold loop_body in E.
  destruct (seg_end uo bo O segL _ f _ t ob E) as [[-> | ->] | (s1 & f1 & t1 & Hp & Hr)]; try exact I.
  rewrite segL_val in Hp. got Hp.
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as _ <-; exact I |].
  cbn [run node_run cstk] in Hr.
  pose proof (div_pow_range k ltac:(lia)) as Ra.
  pose proof (div_pow_range (k + 1) ltac:(lia)) as Rb.
  assert (Eq : Z.quot (s64 (loc 2)) 10 = - (A / 10 ^ (k + 1))).
  { rewrite H2. rewrite quot_neg by lia. rewrite div_pow_step by lia. reflexivity. }
  rewrite Eq in Hr.
  set (b := A / 10 ^ (k + 1)) in *.
  assert (Hs64 : s64 ((- b) mod M64) = - b) by (apply s64_of_mod; unfold H63 in *; lia).
  assert (E1 : u32 ((u32 (loc 1) - 1) mod M32) = 48 - (k + 1)).
  { rewrite H1. rewrite Z.mod_small by (unfold M32; lia). rewrite u32_small by (unfold M32; lia). lia. }
  assert (Hbytes : forall j, 0 <= j < k + 1 ->
                   mstore mem 1 (u32 ((u32 (loc 1) - 1) mod M32) + 0) (round_byte (loc 2)) (47 - j) = digit j).
  { intros j Hj. rewrite E1, Z.add_0_r. destruct (Z.eq_dec j k) as [-> | Hne].
    - replace (47 - k) with (48 - (k + 1)) by lia.
      rewrite (round_byte_is (loc 2) (A / 10 ^ k) ltac:(lia) H2).
      pose proof (Z.mod_pos_bound (A / 10 ^ k) 10 ltac:(lia)).
      rewrite stored_at by lia. reflexivity.
    - rewrite stored_out by lia. apply Hd. lia. }
  destruct (u64 ((- b) mod M64) =? 0) eqn:Ez.
  - (* nothing is left *)
    change (u32 0 =? 0) with true in Hr. cbv iota in Hr.
    destruct f1 as [|f1]; cbn [run] in Hr; injection Hr as _ <-; [exact I |].
    cbn [dbpost with_stk cstk cloc cmem]. split; [reflexivity |]. split; [| reflexivity].
    assert (Hb0 : b = 0).
    { apply Z.eqb_eq in Ez. unfold u64 in Ez. rewrite Z.mod_mod in Ez by (unfold M64; lia).
      rewrite Ez in Hs64. change (s64 0) with 0 in Hs64. lia. }
    unfold DDONE. split; [| split; [lia | split; [exact Hb0 | split; [| exact Hbytes]]]].
    + unfold upd_loc. change (2 =? 1) with false. change (1 =? 1) with true. cbv iota. exact E1.
    + intros Hk1. replace (k + 1 - 1) with k by lia. destruct Hnz as [-> | Hn]; [lia | exact Hn].
  - (* something is left: again *)
    change (u32 1 =? 0) with false in Hr. cbv iota in Hr. injection Hr as _ <-.
    cbn [dbpost with_stk cloc cmem]. split; [| reflexivity].
    assert (Hb0 : b <> 0).
    { intro Hc. apply Z.eqb_neq in Ez. apply Ez. rewrite Hc. reflexivity. }
    pose proof (few_rounds (k + 1) ltac:(lia) Hb0) as Hk1.
    unfold DINV, upd_loc. change (2 =? 1) with false. change (1 =? 1) with true. change (2 =? 2) with true.
    cbv iota. rewrite Hs64.
    split; [exact E1 |]. split; [lia |]. split; [reflexivity |]. split; [right; exact Hb0 | exact Hbytes].
Qed.

Definition dlpost (f3 : Z) (o : outcome) : Prop :=
  match o with
  | ONext s' => cstk s' = [] /\ (exists k, DDONE k (cloc s') (cmem s')) /\ cloc s' 3 = f3
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma dloop_ok : forall f loc mem glo ev tr o k,
  run uo bo O f [NLoop 28 false loop_body] (mkC loc [] mem glo ev) = (tr, o) -> DINV k loc mem ->
  dlpost (loc 3) o.
Proof.
  induction f as [|f IH]; intros loc mem glo ev tr o k E HI.
  - cbn [run] in E. injection E as _ <-. exact I.
  - destruct (run_one uo bo O f _ _ tr o E) as (o1 & Hn1 & Ho). clear E.
    cbn [node_run cstk] in Hn1. rewrite with_stk_mk in Hn1.
    destruct (run uo bo O f loop_body _) as [t ob] eqn:Eb in Hn1.
    pose proof (dbody_ok f loc mem glo ev t ob k Eb HI) as Hb0.
    destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [dbpost] in Hb0; try contradiction.
    + destruct Hb0 as (Hstk & HD & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1].
      cbn [cstk cloc cmem] in Hstk, HD, H3. subst stk1.
      cbn [leave] in Hn1. unfold leave_at in Hn1. cbn [arity Nat.leb cstk firstn app] in Hn1.
      rewrite with_stk_mk in Hn1. injection Hn1 as _ <-.
      assert (G : dlpost (loc 3) (ONext (mkC loc1 [] mem1 glo1 ev1))).
      { cbn [dlpost cstk cloc cmem]. split; [reflexivity |]. split; [exists (k + 1); exact HD | exact H3]. }
      destruct Ho as [-> | (s' & Ex & [-> | ->])]; [exact G | injection Ex as <-; exact G | exact I].
    + destruct Hb0 as (HI' & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cloc cmem] in HI', H3.
      rewrite with_stk_mk in Hn1.
      destruct (run uo bo O f [NLoop 28 false loop_body] _) as [t' o'] eqn:E' in Hn1. injection Hn1 as _ <-.
      pose proof (IH loc1 mem1 glo1 ev1 t' o' (k + 1) E' HI') as Hl. rewrite H3 in Hl.
      destruct Ho as [-> | (s' & -> & [-> | ->])]; [exact Hl | exact Hl | exact I].
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
    + cbn [leave] in Hn1. injection Hn1 as _ <-.
      destruct Ho as [-> | (s' & Ex & _)]; [exact I | discriminate Ex].
Qed.

Lemma dloop_node : forall f loc mem glo ev t o1 k,
  node_run uo bo O (run uo bo O f) (NLoop 28 false loop_body) (mkC loc [] mem glo ev) = (t, o1) ->
  DINV k loc mem -> dlpost (loc 3) o1.
Proof.
  intros f loc mem glo ev t o1 k E HI. cbn [node_run cstk] in E. rewrite with_stk_mk in E.
  destruct (run uo bo O f loop_body _) as [t' ob] eqn:Eb in E.
  pose proof (dbody_ok f loc mem glo ev t' ob k Eb HI) as Hb0.
  destruct ob as [s1 | [|l] s1 | s1 | |]; cbn [dbpost] in Hb0; try contradiction.
  - destruct Hb0 as (Hstk & HD & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1].
    cbn [cstk cloc cmem] in Hstk, HD, H3. subst stk1.
    cbn [leave] in E. unfold leave_at in E. cbn [arity Nat.leb cstk firstn app] in E.
    rewrite with_stk_mk in E. injection E as _ <-.
    cbn [dlpost cstk cloc cmem]. split; [reflexivity |]. split; [exists (k + 1); exact HD | exact H3].
  - destruct Hb0 as (HI' & H3). destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cloc cmem] in HI', H3.
    rewrite with_stk_mk in E.
    destruct (run uo bo O f [NLoop 28 false loop_body] _) as [t2 o2] eqn:E2 in E. injection E as _ <-.
    pose proof (dloop_ok f loc1 mem1 glo1 ev1 t2 o2 (k + 1) E2 HI') as Hl. rewrite H3 in Hl. exact Hl.
  - cbn [leave] in E. injection E as _ <-. exact I.
  - cbn [leave] in E. injection E as _ <-. exact I.
Qed.

(* What is said of a run's end: `nd` digits that end at 48, the last of them
   not 0 unless it is the only one, each the digit of its place; with `neg`
   not 0, a `-` in front and one more for the length. *)
Definition dwrote (neg : Z) (o : outcome) : Prop :=
  match o with
  | ONext s' => exists nd, 1 <= nd <= 19 /\ A / 10 ^ nd = 0 /\ (1 < nd -> A / 10 ^ (nd - 1) <> 0)
                  /\ (forall j, 0 <= j < nd -> cmem s' (47 - j) = digit j)
                  /\ (if u32 neg =? 0 then cstk s' = [nd] else cstk s' = [nd + 1] /\ cmem s' (47 - nd) = 45)
  | OTrap => True
  | OFuel => True
  | _ => False
  end.

Lemma dafter_ok : forall f loc mem glo ev tr o k,
  run uo bo O f after_loop (mkC loc [] mem glo ev) = (tr, o) -> DDONE k loc mem -> dwrote (loc 3) o.
Proof.
  intros f loc mem glo ev tr o k E (H1 & Hk & Hz & Hnz & Hd). unfold after_loop in E.
  destruct (seg_end uo bo O segM _ f _ tr o E) as [[-> | ->] | (sM & fM & tM & Hp & E1)]; try exact I.
  rewrite segM_steps in Hp. got Hp.
  destruct fM as [|fM]; [cbn [run] in E1; injection E1 as _ <-; exact I |].
  apply (run_if uo bo O) in E1. destruct E1 as (tb & ob & Eb & Hrest).
  destruct (u32 (loc 3) =? 0) eqn:E3.
  - (* no sign *)
    destruct fM as [|fM]; cbn [run] in Eb; injection Eb as _ <-; cbn [leave] in Hrest; [subst o; exact I |].
    unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest. rewrite with_stk_mk in Hrest.
    destruct Hrest as (t2 & E2).
    destruct (plains_end uo bo O segE _ _ t2 o E2) as [[-> | ->] | (sE & Hp & ->)]; try exact I.
    rewrite segE_steps in Hp. got Hp. cbn [dwrote cstk cmem]. exists k. rewrite E3, H1.
    split; [lia |]. split; [exact Hz |]. split; [exact Hnz |]. split; [exact Hd |].
    f_equal. replace (48 - (48 - k)) with k by lia. apply Z.mod_small. unfold M32. lia.
  - (* the sign, one byte further down *)
    destruct (plains_end uo bo O segS _ _ tb ob Eb) as [[-> | ->] | (sS & Hp & ->)];
      [cbn [leave] in Hrest; subst o; exact I | cbn [leave] in Hrest; subst o; exact I |].
    rewrite segS_steps in Hp. got Hp.
    cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
    rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
    destruct (plains_end uo bo O segE _ _ t2 o E2) as [[-> | ->] | (sE & Hp & ->)]; try exact I.
    rewrite segE_steps in Hp. got Hp. cbn [dwrote cstk cmem]. exists k. rewrite E3.
    assert (E1' : u32 ((u32 (loc 1) - 1) mod M32) = 48 - (k + 1)).
    { rewrite H1. rewrite Z.mod_small by (unfold M32; lia). rewrite u32_small by (unfold M32; lia). lia. }
    split; [lia |]. split; [exact Hz |]. split; [exact Hnz |]. split; [| split].
    + intros j Hj. rewrite E1', Z.add_0_r. rewrite stored_out by lia. apply Hd. exact Hj.
    + f_equal. unfold upd_loc. change (1 =? 1) with true. cbv iota. rewrite E1'.
      replace (48 - (48 - (k + 1))) with (k + 1) by lia. apply Z.mod_small. unfold M32. lia.
    + rewrite E1', Z.add_0_r. replace (47 - k) with (48 - (k + 1)) by lia. apply stored_at. lia.
Qed.

Lemma whole_ok : forall f loc mem glo ev tr o,
  A = Z.abs (s64 (loc 0)) ->
  run uo bo O f itoa_tree (mkC loc [] mem glo ev) = (tr, o) -> dwrote (below loc) o.
Proof.
  intros f loc mem glo ev tr o HA E. unfold itoa_tree in E.
  destruct (seg_end uo bo O segH _ f _ tr o E) as [[-> | ->] | (sH & fH & tH & Hp & E1)]; try exact I.
  rewrite segH_steps in Hp. got Hp.
  set (lH := upd_loc (upd_loc loc 1 48) 3 (below loc)) in *.
  destruct fH as [|fH]; [cbn [run] in E1; injection E1 as _ <-; exact I |].
  apply (run_if uo bo O) in E1. destruct E1 as (tb & ob & Eb & Hrest).
  (* either way: local 2 is minus the absolute value, and nothing else is set *)
  assert (Hset : (ob = OFuel \/ ob = OTrap)
                 \/ exists v, ob = ONext (mkC (upd_loc lH 2 v) [] mem glo ev) /\ s64 v = - A).
  { destruct (u32 (below loc) =? 0) eqn:Eu.
    - destruct (plains_end uo bo O segP _ _ tb ob Eb) as [Hx | (sP & Hp & ->)]; [left; exact Hx |].
      rewrite segP_val in Hp. got Hp. right. eexists. split; [reflexivity |].
      assert (En : 0 <= s64 (loc 0)).
      { unfold below in Eu. destruct (s64 (loc 0) <? 0) eqn:En; [vm_compute in Eu; discriminate Eu |].
        apply Z.ltb_ge in En. exact En. }
      change (lH 0) with (loc 0). rewrite s64_neg by exact En. rewrite HA. rewrite Z.abs_eq by exact En.
      reflexivity.
    - destruct (plains_end uo bo O segN _ _ tb ob Eb) as [Hx | (sN & Hp & ->)]; [left; exact Hx |].
      rewrite segN_steps in Hp. got Hp. right. eexists. split; [reflexivity |].
      assert (En : s64 (loc 0) < 0).
      { unfold below in Eu. destruct (s64 (loc 0) <? 0) eqn:En; [apply Z.ltb_lt in En; exact En |].
        vm_compute in Eu. discriminate Eu. }
      change (lH 0) with (loc 0). rewrite HA. rewrite Z.abs_neq by lia. lia. }
  destruct Hset as [[-> | ->] | (v & -> & Hv)]; [cbn [leave] in Hrest; subst o; exact I
                                                | cbn [leave] in Hrest; subst o; exact I |].
  cbn [leave] in Hrest. unfold leave_at in Hrest. cbn [arity Nat.leb cstk firstn app] in Hrest.
  rewrite with_stk_mk in Hrest. destruct Hrest as (t2 & E2).
  set (l2 := upd_loc lH 2 v) in *.
  assert (HI : DINV 0 l2 mem).
  { unfold DINV. change (l2 1) with 48. change (u32 48) with 48. change (l2 2) with v.
    change (10 ^ 0) with 1. rewrite Z.div_1_r.
    split; [reflexivity |]. split; [lia |]. split; [exact Hv |]. split; [left; reflexivity | intros j Hj; lia]. }
  destruct fH as [|fH]; [cbn [run] in E2; injection E2 as _ <-; exact I |].
  destruct (run_cons uo bo O fH _ _ _ t2 o E2) as (t3 & o3 & Hn3 & Hgo).
  pose proof (dloop_node fH l2 mem glo ev t3 o3 0 Hn3 HI) as Hl.
  destruct o3 as [s3 | l s3 | s3 | |]; cbn [dlpost] in Hl; try contradiction.
  - destruct Hl as (Hstk & (k & HD) & H3). destruct Hgo as (t4 & E4).
    destruct s3 as [loc3 stk3 mem3 glo3 ev3]. cbn [cstk cloc cmem] in Hstk, HD, H3. subst stk3.
    pose proof (dafter_ok fH loc3 mem3 glo3 ev3 t4 o k E4 HD) as Hw. rewrite H3 in Hw.
    change (l2 3) with (below loc) in Hw. exact Hw.
  - subst o. exact I.
  - subst o. exact I.
Qed.

End Digits.

(* In every run of the tree that ends in a state, when the remainder
   instruction is the signed remainder: `nd` digits end at address 48, each
   the decimal digit of its place in the number's absolute value, the first
   of them not 0 unless the number is 0; below 0, a `-` in front of them; and
   the one value left is how many bytes that is. *)
Theorem itoa_digits : forall uo bo O f s tr o,
  (forall a b, u64 (bo 129 a b) = u64 (Z.rem (s64 a) (s64 b))) ->
  run uo bo O f itoa_tree s = (tr, o) ->
  cstk s = [] ->
  forall s', outst o s' ->
    exists nd,
      1 <= nd <= 19
      /\ Z.abs (s64 (cloc s 0)) / 10 ^ nd = 0
      /\ (1 < nd -> Z.abs (s64 (cloc s 0)) / 10 ^ (nd - 1) <> 0)
      /\ (forall k, 0 <= k < nd -> cmem s' (47 - k) = 48 + (Z.abs (s64 (cloc s 0)) / 10 ^ k) mod 10)
      /\ (if s64 (cloc s 0) <? 0 then cstk s' = [nd + 1] /\ cmem s' (47 - nd) = 45 else cstk s' = [nd]).
Proof.
  intros uo bo O f [loc stk mem glo ev] tr o Hrem E Hs s' Hs'. cbn [cstk cmem cloc] in *. subst stk.
  assert (HA : 0 <= Z.abs (s64 (loc 0)) <= H63) by (pose proof (s64_range (loc 0)); unfold H63 in *; lia).
  pose proof (whole_ok uo bo O Hrem (Z.abs (s64 (loc 0))) HA f loc mem glo ev tr o eq_refl E) as W.
  destruct o as [s1 | l s1 | s1 | |]; cbn [dwrote] in W; try contradiction.
  cbn [outst] in Hs'. subst s1. destruct W as (nd & Hn & Hz & Hnz & Hd & Hl).
  exists nd. split; [exact Hn |]. split; [exact Hz |]. split; [exact Hnz |]. split; [exact Hd |].
  unfold below in Hl. destruct (s64 (loc 0) <? 0).
  - change (u32 1 =? 0) with false in Hl. exact Hl.
  - change (u32 0 =? 0) with true in Hl. exact Hl.
Qed.

Print Assumptions itoa_digits.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

Definition module_itoas (wasm : list Z) (f : Z) : Prop := module_tree wasm f = Some itoa_tree.

Theorem module_itoa_ends : forall wasm f,
  module_itoas wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    cstk s = [] ->
    forall s', outst o s' ->
      o = ONext s'
      /\ exists len, cstk s' = [len] /\ 1 <= len <= 20
                     /\ (forall y, ~ (48 - len <= y < 48) -> cmem s' y = cmem s y).
Proof.
  intros wasm f Ht tree Ht' uo bo O fuel s tr o E Hs s' Hs'.
  unfold module_itoas in Ht. rewrite Ht in Ht'. injection Ht' as <-.
  exact (itoa_ends uo bo O fuel s tr o E Hs s' Hs').
Qed.

Definition itoas_all (wasm : list Z) (fs : list Z) : list (Z * bool) :=
  let MT := module_trees wasm in
  map (fun f => (f, match tab MT f with Some t => tree_eqb t itoa_tree | None => false end)) fs.

Theorem itoas_all_sound : forall wasm fs f,
  In (f, true) (itoas_all wasm fs) -> module_itoas wasm f.
Proof.
  intros wasm fs f H. unfold itoas_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as (f' & E & _). injection E as -> E.
  destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E].
  apply tree_eqb_eq in E. subst t.
  exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
Qed.

Theorem module_itoa_digits : forall wasm f,
  module_itoas wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s tr o,
    (forall a b, u64 (bo 129 a b) = u64 (Z.rem (s64 a) (s64 b))) ->
    run uo bo O fuel tree s = (tr, o) ->
    cstk s = [] ->
    forall s', outst o s' ->
      exists nd,
        1 <= nd <= 19
        /\ Z.abs (s64 (cloc s 0)) / 10 ^ nd = 0
        /\ (1 < nd -> Z.abs (s64 (cloc s 0)) / 10 ^ (nd - 1) <> 0)
        /\ (forall k, 0 <= k < nd -> cmem s' (47 - k) = 48 + (Z.abs (s64 (cloc s 0)) / 10 ^ k) mod 10)
        /\ (if s64 (cloc s 0) <? 0 then cstk s' = [nd + 1] /\ cmem s' (47 - nd) = 45 else cstk s' = [nd]).
Proof.
  intros wasm f Ht tree Ht' uo bo O fuel s tr o Hrem E Hs s' Hs'.
  unfold module_itoas in Ht. rewrite Ht in Ht'. injection Ht' as <-.
  exact (itoa_digits uo bo O fuel s tr o Hrem E Hs s' Hs').
Qed.

Print Assumptions module_itoa_ends.
Print Assumptions module_itoa_digits.
Print Assumptions itoas_all_sound.
