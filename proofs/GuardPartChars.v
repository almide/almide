(* Almide trust spine — the routine that counts a string's characters, as it
   ships.

   Called with a string's block (its length in bytes at +4, its bytes from
   +12): it walks the bytes and counts those that are NOT a continuation
   byte of UTF-8 (a byte whose top two bits are 1 0), in a 64-bit count.

   `chars_tree` is its 32 instructions. It holds a loop and no call; it is
   followed FORWARDS (GuardPartFuel.v).

     chars_runs   from an empty stack the routine HAS a run that ends at its
                  end, with one value on the stack: the number of indices
                  below the length whose byte is not a continuation byte.
                  Memory, globals and the count of calls as they were.
     chars_ends   and every run that did not stop for want of fuel is that
                  run (`run_one`).

   No premise: the bytes are read at the addresses the routine computes (as
   32 bits hold them).

   NOT SAID: that the argument is a string, or that its bytes are UTF-8. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel.
Import ListNotations.
Open Scope Z_scope.

Definition chars_pre : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QLoad 40 4); NPlain 5 (QSet 2); NPlain 7 (QConst 0); NPlain 9 (QSet 1);
   NPlain 11 (QConst 0); NPlain 13 (QSet 3)].

Definition chars_body : list node :=
  [NPlain 19 (QGet 1); NPlain 21 (QGet 2); NPlain 23 (QBin 79); NBrIf 24 1; NPlain 26 (QGet 0); NPlain 28 (QGet 1);
   NPlain 30 (QBin 106); NPlain 31 (QLoad 45 12); NPlain 34 (QConst 192); NPlain 37 (QBin 113); NPlain 38 (QConst 128);
   NPlain 41 (QBin 71);
   NIf 42 false false [NPlain 44 (QGet 3); NPlain 46 (QConst 1); NPlain 48 (QBin 124); NPlain 49 (QSet 3)] [];
   NPlain 52 (QGet 1); NPlain 54 (QConst 1); NPlain 56 (QBin 106); NPlain 57 (QSet 1); NBr 59 0].

Definition chars_post : list node := [NPlain 63 (QGet 3)].

Definition chars_tree : list node := chars_pre ++ NBlock 15 false [NLoop 17 false chars_body] :: chars_post.

(* ── the numbers ── *)

(* The length word, and the byte at index `i`. *)
Definition clen (m : Z -> Z) (s : Z) : Z := mle m 4 (u32 s + 4).
Definition cbyte (m : Z -> Z) (s i : Z) : Z := mle m 1 (u32 ((u32 s + u32 i) mod M32) + 12).

(* The byte's top two bits are 1 0: a continuation byte. *)
Definition cont (m : Z -> Z) (s i : Z) : bool := u32 (Z.land (u32 (cbyte m s i)) (u32 192)) =? u32 128.

Section Chars.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 chars_pre chars_body chars_post node_run no_body pstep1 snd fst cstk cloc cmem
    cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at
    arity results app map seq skipn firstn length Nat.leb upd_loc orb andb
    clen cbyte cont].

Lemma pre_eval : forall loc m glo ev,
  exists t loc', evals uo bo O chars_pre (mkC loc [] m glo ev) = (t, ONext (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = 0 /\ loc' 2 = clen m (loc 0) /\ loc' 3 = 0.
Proof. intros loc m glo ev. ev_norm. eexists. eexists. split; [reflexivity |]. repeat split. Qed.

Lemma post_eval : forall loc m glo ev,
  exists t, evals uo bo O chars_post (mkC loc [] m glo ev) = (t, ONext (mkC loc [loc 3] m glo ev)).
Proof. intros loc m glo ev. ev_norm. eexists. reflexivity. Qed.

Lemma body_exit : forall loc m glo ev,
  (u32 (loc 1) <? u32 (loc 2)) = false ->
  exists t, evals uo bo O chars_body (mkC loc [] m glo ev) = (t, OBr 1 (mkC loc [] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (u32 1) with 1. cbv beta iota.
  eexists. reflexivity.
Qed.

Lemma body_lead : forall loc m glo ev,
  (u32 (loc 1) <? u32 (loc 2)) = true ->
  cont m (loc 0) (loc 1) = false ->
  exists t loc',
    evals uo bo O chars_body (mkC loc [] m glo ev) = (t, OBr 0 (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 2 = loc 2 /\ loc' 1 = (u32 (loc 1) + u32 1) mod M32
    /\ loc' 3 = (u64 (loc 3) + u64 1) mod M64.
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (u32 0) with 0. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. eexists. split; [reflexivity |]. repeat split.
Qed.

Lemma body_cont : forall loc m glo ev,
  (u32 (loc 1) <? u32 (loc 2)) = true ->
  cont m (loc 0) (loc 1) = true ->
  exists t loc',
    evals uo bo O chars_body (mkC loc [] m glo ev) = (t, OBr 0 (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 2 = loc 2 /\ loc' 1 = (u32 (loc 1) + u32 1) mod M32
    /\ loc' 3 = loc 3.
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (u32 0) with 0. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 0) with true. cbv beta iota.
  eexists. eexists. split; [reflexivity |]. repeat split.
Qed.

(* ── the count ── *)

Section Spec.

Variable m : Z -> Z.
Variable s : Z.
Variable glo0 : Z -> Z.
Variable ev0 : nat.

(* How many of the first `n` bytes are not continuation bytes. *)
Fixpoint leads (n : nat) : nat :=
  match n with
  | 0%nat => 0%nat
  | S n' => (leads n' + (if cont m s (Z.of_nat n') then 0 else 1))%nat
  end.

Lemma leads_le : forall n, (leads n <= n)%nat.
Proof. induction n as [|n IH]; cbn [leads]; [lia |]. destruct (cont m s (Z.of_nat n)); lia. Qed.

Definition chars_n : nat := Z.to_nat (u32 (clen m s)).

Lemma chars_n_val : Z.of_nat chars_n = u32 (clen m s).
Proof. unfold chars_n. apply Z2Nat.id. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

Lemma chars_n_small : Z.of_nat chars_n < M32.
Proof. rewrite chars_n_val. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

(* `k` rounds before the walk comes to the length. *)
Definition inv (k : nat) (st : cst) : Prop :=
  exists loc, st = mkC loc [] m glo0 ev0
    /\ loc 0 = s /\ loc 2 = clen m s
    /\ loc 1 = Z.of_nat (chars_n - k) /\ loc 3 = Z.of_nat (leads (chars_n - k)) /\ (k <= chars_n)%nat.

Definition walked (o : outcome) : Prop :=
  exists loc, o = OBr 0 (mkC loc [] m glo0 ev0) /\ loc 3 = Z.of_nat (leads chars_n).

Lemma u32_idx : forall j : nat, (j <= chars_n)%nat -> u32 (Z.of_nat j) = Z.of_nat j.
Proof. intros j Hj. unfold u32. apply Z.mod_small. pose proof chars_n_small. lia. Qed.

Lemma loop_runs : forall st, inv chars_n st ->
  exists f tr o, run uo bo O f [NLoop 17 false chars_body] st = (tr, o) /\ walked o /\ o <> OFuel.
Proof.
  apply (loop_forward uo bo O 17%nat false chars_body inv walked eq_refl).
  - intros st (loc & -> & L0 & L2 & L1 & L3 & Hk). rewrite Nat.sub_0_r in L1, L3. cbn [with_stk cstk].
    destruct (body_exit loc m glo0 ev0) as (t & Eb).
    { rewrite L1, L2, <- chars_n_val, (u32_idx chars_n (Nat.le_refl _)). apply Z.ltb_irrefl. }
    exists t, (OBr 1 (mkC loc [] m glo0 ev0)). split; [exact Eb |]. split; [intros s1; discriminate |].
    split; [discriminate |]. exists loc. split; [reflexivity | exact L3].
  - intros k st (loc & -> & L0 & L2 & L1 & L3 & Hk). cbn [with_stk cstk].
    assert (Hlt : (u32 (loc 1) <? u32 (loc 2)) = true).
    { rewrite L1, L2, <- chars_n_val, (u32_idx (chars_n - S k) ltac:(lia)). apply Z.ltb_lt. lia. }
    assert (Hi : (u32 (loc 1) + u32 1) mod M32 = Z.of_nat (chars_n - k)).
    { rewrite L1, (u32_idx (chars_n - S k) ltac:(lia)). change (u32 1) with 1.
      replace (Z.of_nat (chars_n - S k) + 1) with (Z.of_nat (chars_n - k)) by lia.
      apply Z.mod_small. pose proof chars_n_small. lia. }
    assert (Hs : (chars_n - k)%nat = S (chars_n - S k)) by lia.
    destruct (cont m s (Z.of_nat (chars_n - S k))) eqn:Ec.
    + destruct (body_cont loc m glo0 ev0 Hlt ltac:(rewrite L0, L1; exact Ec))
        as (t & loc' & Eb & M0 & M2 & M1 & M3).
      exists t, (mkC loc' [] m glo0 ev0). split; [exact Eb |].
      exists loc'. cbn [with_stk cstk]. split; [reflexivity |].
      rewrite M0, M2, M1, M3, Hi. repeat split; try assumption; try lia.
      rewrite L3, Hs. cbn [leads]. rewrite Ec. f_equal. lia.
    + destruct (body_lead loc m glo0 ev0 Hlt ltac:(rewrite L0, L1; exact Ec))
        as (t & loc' & Eb & M0 & M2 & M1 & M3).
      exists t, (mkC loc' [] m glo0 ev0). split; [exact Eb |].
      exists loc'. cbn [with_stk cstk]. split; [reflexivity |].
      rewrite M0, M2, M1, M3, Hi. repeat split; try assumption; try lia.
      rewrite L3, Hs. cbn [leads]. rewrite Ec.
      pose proof (leads_le (chars_n - S k)) as Hle. pose proof chars_n_small as Hsm.
      unfold u64. change (1 mod M64) with 1.
      rewrite (Z.mod_small (Z.of_nat (leads (chars_n - S k))) M64) by (unfold M64, M32 in *; lia).
      rewrite Z.mod_small by (unfold M64, M32 in *; lia). lia.
Qed.

End Spec.

(* ── the whole routine ── *)

Theorem chars_runs : forall loc m glo ev,
  exists F tr s',
    run uo bo O F chars_tree (mkC loc [] m glo ev) = (tr, ONext s')
    /\ cstk s' = [Z.of_nat (leads m (loc 0) (chars_n m (loc 0)))]
    /\ cmem s' = m /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros loc m glo ev.
  destruct (pre_eval loc m glo ev) as (t1 & loc1 & Epre & P0 & P1 & P2 & P3).
  assert (Hinv : inv m (loc 0) glo ev (chars_n m (loc 0)) (mkC loc1 [] m glo ev)).
  { exists loc1. split; [reflexivity |]. rewrite Nat.sub_diag. cbn [leads].
    repeat split; try assumption. apply Nat.le_refl. }
  destruct (loop_runs m (loc 0) glo ev _ Hinv) as (fL & tL & oL & EL & (loc2 & -> & W3) & HoL).
  destruct (post_eval loc2 m glo ev) as (tp & Ep).
  assert (Hpost : forall s2, leave false (cstk (mkC loc1 [] m glo ev)) (OBr 0 (mkC loc2 [] m glo ev)) = ONext s2 ->
            exists f' t2 o2, run uo bo O f' chars_post s2 = (t2, o2) /\ o2 <> OFuel).
  { intros s2 Hl. cbn in Hl. injection Hl as <-.
    exists (S (wts chars_post)), tp. eexists.
    split; [rewrite (evals_run uo bo O (S (wts chars_post)) chars_post _ eq_refl (Nat.lt_succ_diag_r _)); exact Ep
           | discriminate]. }
  destruct (run_block_then uo bo O 15%nat false [NLoop 17 false chars_body] chars_post
              (mkC loc1 [] m glo ev) fL tL _ EL HoL Hpost) as (FB & trB & o' & EB & Ho' & Hm).
  cbn in Hm. destruct Hm as (f' & t2 & Er).
  pose proof (run_evals uo bo O f' chars_post _ t2 o' eq_refl Er Ho') as Ev.
  assert (Eq : (tp, ONext (mkC loc2 [loc2 3] m glo ev)) = (t2, o')) by (rewrite <- Ep; exact Ev).
  injection Eq as _ <-.
  destruct (run_free_then uo bo O chars_pre (NBlock 15 false [NLoop 17 false chars_body] :: chars_post)
              (mkC loc [] m glo ev) t1 (mkC loc1 [] m glo ev) FB trB _ eq_refl Epre EB Ho') as (F & tr & E).
  exists F, tr. eexists. split; [exact E |]. cbn [cstk cmem cglo cev]. rewrite W3. repeat split.
Qed.

Theorem chars_ends : forall f st tr o,
  run uo bo O f chars_tree st = (tr, o) -> cstk st = [] -> o <> OFuel ->
  exists s', o = ONext s'
    /\ cstk s' = [Z.of_nat (leads (cmem st) (cloc st 0) (chars_n (cmem st) (cloc st 0)))]
    /\ cmem s' = cmem st /\ cglo s' = cglo st /\ cev s' = cev st.
Proof.
  intros f [loc stk m glo ev] tr o E Hs Ho. cbn [cstk] in Hs. subst stk. cbn [cmem cloc cglo cev].
  destruct (chars_runs loc m glo ev) as (F & tr' & s' & E' & Hout).
  destruct (run_one uo bo O f F chars_tree _ tr o tr' _ E Ho E' ltac:(discriminate)) as (_ & ->).
  exists s'. split; [reflexivity | exact Hout].
Qed.

End Chars.

Print Assumptions chars_runs.
Print Assumptions chars_ends.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

Definition module_chars (wasm : list Z) (f : Z) : Prop := module_tree wasm f = Some chars_tree.

Theorem module_chars_ends : forall wasm f,
  module_chars wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O st,
    cstk st = [] ->
    (exists F tr s', run uo bo O F tree st = (tr, ONext s'))
    /\ forall fuel tr o, run uo bo O fuel tree st = (tr, o) -> o <> OFuel ->
         exists s', o = ONext s'
           /\ cstk s' = [Z.of_nat (leads (cmem st) (cloc st 0) (chars_n (cmem st) (cloc st 0)))]
           /\ cmem s' = cmem st /\ cglo s' = cglo st /\ cev s' = cev st.
Proof.
  intros wasm f Ht tree Ht' uo bo O st Hs. unfold module_chars in Ht.
  assert (Et : tree = chars_tree) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - destruct st as [loc stk m glo ev]. cbn [cstk] in Hs. subst stk.
    destruct (chars_runs uo bo O loc m glo ev) as (F & tr & s' & E & _). exists F, tr, s'. exact E.
  - intros fuel tr o E Ho. exact (chars_ends uo bo O fuel st tr o E Hs Ho).
Qed.

Definition chars_all (wasm : list Z) (fs : list Z) : list (Z * bool) :=
  let MT := module_trees wasm in
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t chars_tree | None => false end)) fs.

Theorem chars_all_sound : forall wasm fs f,
  In (f, true) (chars_all wasm fs) -> module_chars wasm f.
Proof.
  intros wasm fs f H. unfold chars_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as (f' & E & _). injection E as -> E.
  exact (tab_is wasm f _ E).
Qed.

Print Assumptions module_chars_ends.
Print Assumptions chars_all_sound.

(* ══ WHAT THE COUNT IS DECIDED BY ══════════════════════════════════════ *)

(* The number the routine returns is decided by the string's length word and
   its bytes below that length: two memories that agree there give the same
   count -- whatever else they hold, the string's other header words among
   it. *)
Lemma leads_ext : forall m m' s n,
  (forall j, (j < n)%nat -> cbyte m s (Z.of_nat j) = cbyte m' s (Z.of_nat j)) ->
  leads m s n = leads m' s n.
Proof.
  intros m m' s. induction n as [|n IH]; intros H; cbn [leads]; [reflexivity |].
  rewrite IH by (intros j Hj; apply H; lia).
  unfold cont. rewrite (H n ltac:(lia)). reflexivity.
Qed.

Theorem chars_val_ext : forall m m' s,
  clen m s = clen m' s ->
  (forall j, (j < chars_n m s)%nat -> cbyte m s (Z.of_nat j) = cbyte m' s (Z.of_nat j)) ->
  leads m s (chars_n m s) = leads m' s (chars_n m' s).
Proof.
  intros m m' s Hl H.
  assert (E : chars_n m' s = chars_n m s) by (unfold chars_n; rewrite Hl; reflexivity).
  rewrite E. apply leads_ext. exact H.
Qed.

Print Assumptions chars_val_ext.
