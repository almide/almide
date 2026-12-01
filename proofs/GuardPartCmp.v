(* Almide trust spine — the routine that orders two strings, as it ships.

   Called with two strings' blocks (a length at +4, the bytes from +12): it
   walks the bytes of both up to the shorter length; at the first place they
   differ it returns -1 or 1 by which byte is the smaller; when none differs
   it returns 0 for equal lengths, else -1 or 1 by which length is the
   smaller.

   `cmp_tree` is its 55 instructions. It holds a loop, so it is followed
   FORWARDS (GuardPartFuel.v): the pieces without a loop by `evals`, the
   rounds of the loop by induction on how many are left.

     cmp_runs   from an empty stack the routine HAS a run that ends in a
                state (at its end or in a return), with one value on the
                stack -- `cmp_val`: by the first index below the shorter
                length at which the two byte sequences differ, else by the
                lengths -- and the memory, the globals and the count of
                calls as they were.
     cmp_ends   and every run that did not stop for want of fuel is that
                run (`run_one`): it ends in such a state.

   The bytes are read at the addresses the routine computes (as 32 bits hold
   them); nothing is assumed of the two blocks.

   NOT SAID: that the arguments are strings (when they are, and lie in the
   address space, `sbyte m a i` is the byte at `a + 12 + i`). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel.
Import ListNotations.
Open Scope Z_scope.

Definition cmp_pre : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QLoad 40 4); NPlain 5 (QSet 4); NPlain 7 (QGet 1); NPlain 9 (QLoad 40
   4); NPlain 12 (QSet 5); NPlain 14 (QGet 4); NPlain 16 (QGet 5); NPlain 18 (QGet 4); NPlain 20 (QGet
   5); NPlain 22 (QBin 73); NPlain 23 QSelect; NPlain 24 (QSet 3); NPlain 26 (QConst 0); NPlain 28 (QSet
   2)].

Definition cmp_body : list node :=
  [NPlain 34 (QGet 2); NPlain 36 (QGet 3); NPlain 38 (QBin 79); NBrIf 39 1; NPlain 41 (QGet 0); NPlain
   43 (QConst 12); NPlain 45 (QBin 106); NPlain 46 (QGet 2); NPlain 48 (QBin 106); NPlain 49 (QLoad 45
   0); NPlain 52 (QSet 6); NPlain 54 (QGet 1); NPlain 56 (QConst 12); NPlain 58 (QBin 106); NPlain 59
   (QGet 2); NPlain 61 (QBin 106); NPlain 62 (QLoad 45 0); NPlain 65 (QSet 7); NPlain 67 (QGet 6);
   NPlain 69 (QGet 7); NPlain 71 (QBin 71); NIf 72 false false [NPlain 74 (QConst 4294967295); NPlain 76
   (QConst 1); NPlain 78 (QGet 6); NPlain 80 (QGet 7); NPlain 82 (QBin 73); NPlain 83 QSelect; NReturn
   84] []; NPlain 86 (QGet 2); NPlain 88 (QConst 1); NPlain 90 (QBin 106); NPlain 91 (QSet 2); NBr 93 0].

Definition cmp_post_l : list node :=
  [NPlain 97 (QGet 4); NPlain 99 (QGet 5); NPlain 101 (QBin 70); NIf 102 false false [NPlain 104 (QConst
   0); NReturn 106] []; NPlain 108 (QConst 4294967295); NPlain 110 (QConst 1); NPlain 112 (QGet 4);
   NPlain 114 (QGet 5); NPlain 116 (QBin 73); NPlain 117 QSelect].

Definition cmp_tree : list node := cmp_pre ++ NBlock 30 false [NLoop 32 false cmp_body] :: cmp_post_l.

(* ── the numbers ── *)

(* A string's length word, and the byte at `i` past its twelve-byte header,
   at the addresses the routine computes. *)
Definition slen (m : Z -> Z) (a : Z) : Z := mle m 4 (u32 a + 4).
Definition sbyte (m : Z -> Z) (a i : Z) : Z := mle m 1 (u32 (add32 (add32 a 12) i) + 0).

(* The shorter of two lengths (`select` on an unsigned comparison). *)
Definition shorter (la lb : Z) : Z := if u32 (if u32 la <? u32 lb then 1 else 0) =? 0 then lb else la.

(* -1 (as 32 bits hold it) when the first is below the second, else 1. *)
Definition sgn (x y : Z) : Z := if u32 (if u32 x <? u32 y then 1 else 0) =? 0 then 1 else 4294967295.

Section Cmp.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 cmp_pre cmp_body cmp_post_l node_run no_body pstep1 snd fst cstk cloc cmem
    cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at
    arity results app map seq skipn firstn length Nat.leb upd_loc orb andb
    slen sbyte shorter sgn add32 sub32 mul32 shl32].

(* The part before the loop: the two lengths, the shorter, the index 0. *)
Definition pre_loc (loc m : Z -> Z) : Z -> Z :=
  upd_loc (upd_loc (upd_loc (upd_loc loc 4 (slen m (loc 0))) 5 (slen m (loc 1)))
    3 (shorter (slen m (loc 0)) (slen m (loc 1)))) 2 0.

Lemma pre_eval : forall loc m glo ev,
  exists t, evals uo bo O cmp_pre (mkC loc [] m glo ev) = (t, ONext (mkC (pre_loc loc m) [] m glo ev)).
Proof. intros loc m glo ev. unfold pre_loc. ev_norm. eexists. reflexivity. Qed.

(* One round of the loop. *)
Lemma body_exit : forall loc m glo ev,
  (u32 (loc 2) <? u32 (loc 3)) = false ->
  exists t, evals uo bo O cmp_body (mkC loc [] m glo ev) = (t, OBr 1 (mkC loc [] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (u32 1) with 1. cbv beta iota.
  eexists. reflexivity.
Qed.

Lemma body_diff : forall loc m glo ev,
  (u32 (loc 2) <? u32 (loc 3)) = true ->
  (u32 (sbyte m (loc 0) (loc 2)) =? u32 (sbyte m (loc 1) (loc 2))) = false ->
  exists t loc',
    evals uo bo O cmp_body (mkC loc [] m glo ev)
    = (t, ORet (mkC loc' [sgn (sbyte m (loc 0) (loc 2)) (sbyte m (loc 1) (loc 2))] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (u32 0) with 0. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. eexists. reflexivity.
Qed.

Lemma body_same : forall loc m glo ev,
  (u32 (loc 2) <? u32 (loc 3)) = true ->
  (u32 (sbyte m (loc 0) (loc 2)) =? u32 (sbyte m (loc 1) (loc 2))) = true ->
  exists t loc',
    evals uo bo O cmp_body (mkC loc [] m glo ev) = (t, OBr 0 (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = loc 1 /\ loc' 3 = loc 3 /\ loc' 4 = loc 4 /\ loc' 5 = loc 5
    /\ loc' 2 = add32 (loc 2) 1.
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (u32 0) with 0. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 0) with true. cbv beta iota.
  eexists. eexists. split; [reflexivity |]. repeat split.
Qed.

(* The part after the loop. *)
Lemma post_eq : forall loc m glo ev,
  (u32 (loc 4) =? u32 (loc 5)) = true ->
  exists t, evals uo bo O cmp_post_l (mkC loc [] m glo ev) = (t, ORet (mkC loc [0] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. reflexivity.
Qed.

Lemma post_ne : forall loc m glo ev,
  (u32 (loc 4) =? u32 (loc 5)) = false ->
  exists t, evals uo bo O cmp_post_l (mkC loc [] m glo ev) = (t, ONext (mkC loc [sgn (loc 4) (loc 5)] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 0) with true. cbv beta iota.
  eexists. reflexivity.
Qed.

(* ── the first place the two differ ── *)

Section Spec.

Variable m : Z -> Z.
Variable a b : Z.

Definition same_at (j : nat) : bool := u32 (sbyte m a (Z.of_nat j)) =? u32 (sbyte m b (Z.of_nat j)).

(* From `j`, of `n` more places: the first where the two differ; `j + n` when
   none does. *)
Fixpoint scan (n j : nat) : nat :=
  match n with
  | 0%nat => j
  | S n' => if same_at j then scan n' (S j) else j
  end.

Lemma scan_spec : forall n j,
  (j <= scan n j <= j + n)%nat
  /\ (forall x, (j <= x < scan n j)%nat -> same_at x = true)
  /\ ((scan n j < j + n)%nat -> same_at (scan n j) = false).
Proof.
  induction n as [|n IH]; intros j; cbn [scan].
  - split; [lia |]. split; [intros x Hx; lia | lia].
  - destruct (same_at j) eqn:E.
    + destruct (IH (S j)) as (A & B & C). split; [lia |]. split.
      * intros x Hx. destruct (Nat.eq_dec x j) as [-> |]; [exact E | apply B; lia].
      * intros Hr. apply C. lia.
    + split; [lia |]. split; [intros x Hx; lia | intros _; exact E].
Qed.

(* The shorter length, and the place the walk ends at. *)
Definition cmp_n : nat := Z.to_nat (u32 (shorter (slen m a) (slen m b))).
Definition cmp_d : nat := scan cmp_n 0.

(* What is returned. *)
Definition cmp_val : Z :=
  if (cmp_d <? cmp_n)%nat then sgn (sbyte m a (Z.of_nat cmp_d)) (sbyte m b (Z.of_nat cmp_d))
  else if u32 (slen m a) =? u32 (slen m b) then 0 else sgn (slen m a) (slen m b).

Lemma cmp_n_val : Z.of_nat cmp_n = u32 (shorter (slen m a) (slen m b)).
Proof.
  unfold cmp_n. apply Z2Nat.id. unfold u32. apply Z.mod_pos_bound. unfold M32. lia.
Qed.

Lemma cmp_n_small : Z.of_nat cmp_n < M32.
Proof. rewrite cmp_n_val. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

Variable glo0 : Z -> Z.
Variable ev0 : nat.

(* `k` rounds before the one the walk ends in. *)
Definition inv (k : nat) (s : cst) : Prop :=
  exists loc, s = mkC loc [] m glo0 ev0
    /\ loc 0 = a /\ loc 1 = b /\ loc 3 = shorter (slen m a) (slen m b)
    /\ loc 4 = slen m a /\ loc 5 = slen m b
    /\ loc 2 = Z.of_nat (cmp_d - k) /\ (k <= cmp_d)%nat.

(* How the loop ends: the walk came to the shorter length, or to a place
   where the two differ. *)
Definition walked (o : outcome) : Prop :=
  (cmp_d = cmp_n
   /\ exists loc, o = OBr 0 (mkC loc [] m glo0 ev0) /\ loc 4 = slen m a /\ loc 5 = slen m b)
  \/ ((cmp_d < cmp_n)%nat
      /\ exists loc, o = ORet (mkC loc [sgn (sbyte m a (Z.of_nat cmp_d)) (sbyte m b (Z.of_nat cmp_d))] m glo0 ev0)).

Lemma u32_nat : forall j : nat, (j <= cmp_n)%nat -> u32 (Z.of_nat j) = Z.of_nat j.
Proof. intros j Hj. unfold u32. apply Z.mod_small. pose proof cmp_n_small. lia. Qed.

Lemma loop_runs : forall s, inv cmp_d s ->
  exists f tr o, run uo bo O f [NLoop 32 false cmp_body] s = (tr, o) /\ walked o /\ o <> OFuel.
Proof.
  pose proof (scan_spec cmp_n 0) as (Hr & Hsame & Hdiff). fold cmp_d in Hr, Hsame, Hdiff.
  apply (loop_forward uo bo O 32%nat false cmp_body inv walked eq_refl).
  - (* the round the walk ends in *)
    intros s (loc & -> & L0 & L1 & L3 & L4 & L5 & L2 & Hk). rewrite Nat.sub_0_r in L2.
    cbn [with_stk cstk].
    destruct (Nat.eq_dec cmp_d cmp_n) as [E | E].
    + destruct (body_exit loc m glo0 ev0) as (t & Eb).
      { rewrite L2, L3, E, cmp_n_val.
        replace (u32 (u32 (shorter (slen m a) (slen m b)))) with (u32 (shorter (slen m a) (slen m b)))
          by (unfold u32; symmetry; apply Z.mod_mod; unfold M32; lia).
        apply Z.ltb_irrefl. }
      exists t, (OBr 1 (mkC loc [] m glo0 ev0)). split; [exact Eb |]. split; [intros s1; discriminate |].
      split; [discriminate |]. left. split; [exact E |]. exists loc. repeat split; assumption.
    + assert (Hlt : (cmp_d < cmp_n)%nat) by lia.
      destruct (body_diff loc m glo0 ev0) as (t & loc' & Eb).
      { rewrite L2, L3, <- cmp_n_val, (u32_nat cmp_d ltac:(lia)).
        apply Z.ltb_lt. lia. }
      { rewrite L0, L1, L2. exact (Hdiff ltac:(lia)). }
      rewrite L0, L1, L2 in Eb.
      eexists. eexists. split; [exact Eb |]. split; [intros s1; discriminate |]. split; [discriminate |].
      right. split; [exact Hlt |]. exists loc'. reflexivity.
  - (* a round before it *)
    intros k s (loc & -> & L0 & L1 & L3 & L4 & L5 & L2 & Hk). cbn [with_stk cstk].
    assert (Hj : (cmp_d - S k < cmp_d)%nat) by lia.
    destruct (body_same loc m glo0 ev0) as (t & loc' & Eb & M0 & M1 & M3 & M4 & M5 & M2).
    { rewrite L2, L3, <- cmp_n_val, (u32_nat (cmp_d - S k) ltac:(lia)).
      apply Z.ltb_lt. lia. }
    { rewrite L0, L1, L2. apply Hsame. lia. }
    exists t, (mkC loc' [] m glo0 ev0). split; [exact Eb |].
    exists loc'. cbn [with_stk cstk]. split; [reflexivity |].
    rewrite M0, M1, M3, M4, M5. repeat split; try assumption; try lia.
    rewrite M2, L2. unfold add32. rewrite (u32_nat (cmp_d - S k) ltac:(lia)). change (u32 1) with 1.
    replace (Z.of_nat (cmp_d - S k) + 1) with (Z.of_nat (cmp_d - k)) by lia.
    apply Z.mod_small. pose proof cmp_n_small. lia.
Qed.

End Spec.

(* ── the whole routine ── *)

(* How a run ends: in a state (at the routine's end or in a return) with the
   one value, and nothing else changed. *)
Definition cmp_out (m : Z -> Z) (a b : Z) (glo : Z -> Z) (ev : nat) (o : outcome) : Prop :=
  exists s', (o = ONext s' \/ o = ORet s')
    /\ cstk s' = [cmp_val m a b] /\ cmem s' = m /\ cglo s' = glo /\ cev s' = ev.

Theorem cmp_runs : forall loc m glo ev,
  exists F tr o, run uo bo O F cmp_tree (mkC loc [] m glo ev) = (tr, o) /\ cmp_out m (loc 0) (loc 1) glo ev o.
Proof.
  intros loc m glo ev.
  destruct (pre_eval loc m glo ev) as (t1 & Epre).
  assert (Hinv : inv m (loc 0) (loc 1) glo ev (cmp_d m (loc 0) (loc 1)) (mkC (pre_loc loc m) [] m glo ev)).
  { exists (pre_loc loc m). split; [reflexivity |]. rewrite Nat.sub_diag.
    split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
    split; [reflexivity |]. split; [reflexivity | apply Nat.le_refl]. }
  destruct (loop_runs m (loc 0) (loc 1) glo ev _ Hinv) as (fL & tL & oL & EL & HW & HoL).
  assert (Hpost : forall s2, leave false (cstk (mkC (pre_loc loc m) [] m glo ev)) oL = ONext s2 ->
            exists f' t2 o2, run uo bo O f' cmp_post_l s2 = (t2, o2) /\ o2 <> OFuel).
  { intros s2 Hl. destruct HW as [(_ & loc2 & -> & _) | (_ & loc2 & ->)]; [| discriminate Hl].
    cbn in Hl. injection Hl as <-.
    destruct (u32 (loc2 4) =? u32 (loc2 5)) eqn:E.
    - destruct (post_eq loc2 m glo ev E) as (t & Ev).
      exists (S (wts cmp_post_l)), t. eexists.
      split; [rewrite (evals_run uo bo O (S (wts cmp_post_l)) cmp_post_l _ eq_refl (Nat.lt_succ_diag_r _)); exact Ev | discriminate].
    - destruct (post_ne loc2 m glo ev E) as (t & Ev).
      exists (S (wts cmp_post_l)), t. eexists.
      split; [rewrite (evals_run uo bo O (S (wts cmp_post_l)) cmp_post_l _ eq_refl (Nat.lt_succ_diag_r _)); exact Ev | discriminate]. }
  destruct (run_block_then uo bo O 30%nat false [NLoop 32 false cmp_body] cmp_post_l
              (mkC (pre_loc loc m) [] m glo ev) fL tL oL EL HoL Hpost)
    as (FB & trB & o' & EB & Ho' & Hm).
  destruct (run_free_then uo bo O cmp_pre (NBlock 30 false [NLoop 32 false cmp_body] :: cmp_post_l)
              (mkC loc [] m glo ev) t1 (mkC (pre_loc loc m) [] m glo ev) FB trB o' eq_refl Epre EB Ho')
    as (F & tr & E).
  exists F, tr, o'. split; [exact E |].
  unfold cmp_out, cmp_val.
  destruct HW as [(Hd & loc2 & -> & M4 & M5) | (Hd & loc2 & ->)].
  - cbn in Hm. destruct Hm as (f' & t2 & Er).
    pose proof (run_evals uo bo O f' cmp_post_l _ t2 o' eq_refl Er Ho') as Ev.
    rewrite Hd, Nat.ltb_irrefl. rewrite <- M4, <- M5.
    destruct (u32 (loc2 4) =? u32 (loc2 5)) eqn:Q.
    + destruct (post_eq loc2 m glo ev Q) as (t & Ev').
      assert (Eq : (t, ORet (mkC loc2 [0] m glo ev)) = (t2, o')) by (rewrite <- Ev'; exact Ev).
      injection Eq as _ <-.
      eexists. split; [right; reflexivity |]. repeat split.
    + destruct (post_ne loc2 m glo ev Q) as (t & Ev').
      assert (Eq : (t, ONext (mkC loc2 [sgn (loc2 4) (loc2 5)] m glo ev)) = (t2, o')) by (rewrite <- Ev'; exact Ev).
      injection Eq as _ <-.
      eexists. split; [left; reflexivity |]. repeat split.
  - cbn in Hm. subst o'. apply Nat.ltb_lt in Hd. rewrite Hd.
    eexists. split; [right; reflexivity |]. repeat split.
Qed.

(* Every run that did not stop for want of fuel is that one. *)
Theorem cmp_ends : forall f s tr o,
  run uo bo O f cmp_tree s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  cmp_out (cmem s) (cloc s 0) (cloc s 1) (cglo s) (cev s) o.
Proof.
  intros f [loc stk m glo ev] tr o E Hs Ho. cbn [cstk] in Hs. subst stk. cbn [cmem cloc cglo cev].
  destruct (cmp_runs loc m glo ev) as (F & tr' & o' & E' & Hout).
  assert (Ho' : o' <> OFuel).
  { destruct Hout as (s' & [-> | ->] & _); discriminate. }
  destruct (run_one uo bo O f F cmp_tree _ tr o tr' o' E Ho E' Ho') as (_ & ->). exact Hout.
Qed.

End Cmp.

Print Assumptions cmp_runs.
Print Assumptions cmp_ends.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

Definition module_cmps (wasm : list Z) (f : Z) : Prop := module_tree wasm f = Some cmp_tree.

(* Of such a function, from a state with an empty stack: it has a run that
   ends in a state with the one value `cmp_val` and nothing else changed, and
   every run that did not stop for want of fuel ends so. *)
Theorem module_cmp_ends : forall wasm f,
  module_cmps wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O s,
    cstk s = [] ->
    (exists F tr o, run uo bo O F tree s = (tr, o)
                    /\ cmp_out (cmem s) (cloc s 0) (cloc s 1) (cglo s) (cev s) o)
    /\ (forall fuel tr o, run uo bo O fuel tree s = (tr, o) -> o <> OFuel ->
          cmp_out (cmem s) (cloc s 0) (cloc s 1) (cglo s) (cev s) o).
Proof.
  intros wasm f Ht tree Ht' uo bo O s Hs. unfold module_cmps in Ht. rewrite Ht in Ht'. injection Ht' as <-.
  split.
  - destruct s as [loc stk m glo ev]. cbn [cstk] in Hs. subst stk. exact (cmp_runs uo bo O loc m glo ev).
  - intros fuel tr o E Ho. exact (cmp_ends uo bo O fuel s tr o E Hs Ho).
Qed.

Definition cmps_all (wasm : list Z) (fs : list Z) : list (Z * bool) :=
  let MT := module_trees wasm in
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t cmp_tree | None => false end)) fs.

Theorem cmps_all_sound : forall wasm fs f,
  In (f, true) (cmps_all wasm fs) -> module_cmps wasm f.
Proof.
  intros wasm fs f H. unfold cmps_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as (f' & E & _). injection E as -> E.
  exact (tab_is wasm f _ E).
Qed.

Print Assumptions module_cmp_ends.
Print Assumptions cmps_all_sound.
