(* Almide trust spine — the routine that hashes a string's bytes, as it
   ships.

   Called with a string's block (its length in bytes at +4, its bytes from
   +12): it folds the bytes eight at a time into a 64-bit number that starts
   as the length -- while more than eight bytes remain, the next eight; then
   the LAST eight bytes of the string (the eight that end where the string
   ends), shifted so that only the bytes not yet folded count -- and returns
   32 bits of a last mixing of it.

   `sh_tree` is its 56 instructions. It holds a loop and no call; it is
   followed FORWARDS (GuardPartFuel.v).

     shash_runs   from an empty stack the routine HAS a run that ends at its
                  end, with one value on the stack: `sh_val`, written from
                  the length word and the eight-byte words named above.
                  Memory, globals and the count of calls as they were.
     shash_ends   and every run that did not stop for want of fuel is that
                  run (`run_one`).

   No premise: the words are read at the addresses the routine computes (as
   32 bits hold them).

   TWO OPERATIONS HAVE NO MEANING IN THE REFERENCE RUN: the 64-bit exclusive
   or (133) and the 64-bit shift right (136). The run takes each as SOME
   function of its two operands (`bo`), and so does `sh_val`: what is said is
   which words are read, in which order, and how they are put together with
   those two functions and the multiplication -- for whatever the two are.

   NOT SAID: that the argument is a string; that the words read lie inside
   it (a string shorter than eight bytes has its last eight bytes begin
   before its first byte: the routine reads them and shifts them out, which
   only the shift's meaning would show); anything of how well it hashes. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel.
Import ListNotations.
Open Scope Z_scope.

Definition sh_pre : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QLoad 40 4); NPlain 5 (QTee 1); NPlain 7 (QUn 173); NPlain 8 (QSet 3);
   NPlain 10 (QGet 0); NPlain 12 (QConst 4); NPlain 14 (QBin 106); NPlain 15 (QSet 2)].

Definition sh_body : list node :=
  [NPlain 21 (QGet 1); NPlain 23 (QConst 8); NPlain 25 (QBin 77); NBrIf 26 1;
   NPlain 28 (QGet 3); NPlain 30 (QGet 2); NPlain 32 (QLoad 41 8); NPlain 35 (QBin 133);
   NPlain 36 (QConst 2654435761); NPlain 42 (QBin 126); NPlain 43 (QSet 3);
   NPlain 45 (QGet 2); NPlain 47 (QConst 8); NPlain 49 (QBin 106); NPlain 50 (QSet 2);
   NPlain 52 (QGet 1); NPlain 54 (QConst 8); NPlain 56 (QBin 107); NPlain 57 (QSet 1); NBr 59 0].

Definition sh_tail : list node :=
  [NPlain 67 (QGet 3); NPlain 69 (QGet 2); NPlain 71 (QGet 1); NPlain 73 (QBin 106); NPlain 74 (QLoad 41 0);
   NPlain 77 (QGet 1); NPlain 79 (QConst 4294967288); NPlain 81 (QBin 108); NPlain 82 (QUn 173);
   NPlain 83 (QBin 136); NPlain 84 (QBin 133); NPlain 85 (QConst 2654435761); NPlain 91 (QBin 126);
   NPlain 92 (QSet 3)].

Definition sh_fin : list node :=
  [NPlain 95 (QGet 3); NPlain 97 (QConst 32); NPlain 99 (QBin 136); NPlain 100 (QGet 3); NPlain 102 (QBin 133);
   NPlain 103 (QConst 2654435761); NPlain 109 (QBin 126); NPlain 110 (QConst 32); NPlain 112 (QBin 136);
   NPlain 113 (QUn 167)].

Definition sh_post : list node := NPlain 63 (QGet 1) :: NIf 65 false false sh_tail [] :: sh_fin.

Definition sh_tree : list node := sh_pre ++ NBlock 17 false [NLoop 19 false sh_body] :: sh_post.

Lemma u32_lt : forall x, 0 <= u32 x < M32.
Proof. intros x. unfold u32. apply Z.mod_pos_bound. unfold M32. lia. Qed.

Lemma u32_mod : forall x, u32 (x mod M32) = x mod M32.
Proof. intros x. unfold u32. apply Z.mod_mod. unfold M32. lia. Qed.

Section SHash.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* ── the numbers ── *)

(* One word folded in: exclusive or (whatever `bo 133` is), then times the
   constant, as 64 bits hold it. *)
Definition sh_h (h w : Z) : Z := (u64 (bo 133 h w) * u64 2654435761) mod M64.

(* The length word; where round `k` stands (its word is read eight past it). *)
Definition sh_len (m : Z -> Z) (s : Z) : Z := mle m 4 (u32 s + 4).
Definition sh_p (s : Z) (k : nat) : Z := (u32 s + 4 + 8 * Z.of_nat k) mod M32.

(* The number after `k` rounds. *)
Fixpoint sh_fold (k : nat) (m : Z -> Z) (s : Z) : Z :=
  match k with
  | 0%nat => u32 (sh_len m s)
  | S k' => sh_h (sh_fold k' m s) (mle m 8 (u32 (sh_p s k') + 8))
  end.

(* How many rounds: one for every eight bytes but the last eight (or fewer);
   and how many bytes are then left -- none for an empty string, else one to
   eight. *)
Definition sh_rounds (m : Z -> Z) (s : Z) : nat := Z.to_nat ((u32 (sh_len m s) - 1) / 8).
Definition sh_rem (m : Z -> Z) (s : Z) : Z := u32 (sh_len m s) - 8 * Z.of_nat (sh_rounds m s).

(* The last word: the eight bytes that end `r` bytes past where the rounds
   stopped, shifted (whatever `bo 136` is) by `-8 r` as 32 bits hold it. *)
Definition sh_tailr (m : Z -> Z) (p r h : Z) : Z :=
  sh_h h (bo 136 (mle m 8 (u32 ((u32 p + r) mod M32) + 0)) (u32 ((r * u32 4294967288) mod M32))).

(* The last mixing, and its 32 bits. *)
Definition sh_out (h : Z) : Z :=
  u64 (bo 136 ((u64 (bo 133 (bo 136 h 32) h) * u64 2654435761) mod M64) 32) mod M32.

Definition sh_val (m : Z -> Z) (s : Z) : Z :=
  sh_out (if sh_rem m s =? 0 then sh_fold (sh_rounds m s) m s
          else sh_tailr m (sh_p s (sh_rounds m s)) (sh_rem m s) (sh_fold (sh_rounds m s) m s)).

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 sh_pre sh_body sh_tail sh_fin sh_post node_run no_body pstep1 snd fst cstk
    cloc cmem cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave
    leave_at arity results app map seq skipn firstn length Nat.leb upd_loc orb andb
    sh_h sh_len sh_tailr sh_out].

Lemma pre_eval : forall loc m glo ev,
  exists t loc', evals uo bo O sh_pre (mkC loc [] m glo ev) = (t, ONext (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = sh_len m (loc 0) /\ loc' 2 = (u32 (loc 0) + u32 4) mod M32
    /\ loc' 3 = u32 (sh_len m (loc 0)).
Proof. intros loc m glo ev. ev_norm. eexists. eexists. split; [reflexivity |]. repeat split. Qed.

Lemma body_exit : forall loc m glo ev,
  (u32 8 <? u32 (loc 1)) = false ->
  exists t, evals uo bo O sh_body (mkC loc [] m glo ev) = (t, OBr 1 (mkC loc [] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (u32 1) with 1. cbv beta iota.
  eexists. reflexivity.
Qed.

Lemma body_more : forall loc m glo ev,
  (u32 8 <? u32 (loc 1)) = true ->
  exists t loc',
    evals uo bo O sh_body (mkC loc [] m glo ev) = (t, OBr 0 (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = (u32 (loc 1) - u32 8) mod M32 /\ loc' 2 = (u32 (loc 2) + u32 8) mod M32
    /\ loc' 3 = sh_h (loc 3) (mle m 8 (u32 (loc 2) + 8)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (u32 0) with 0. cbv beta iota.
  eexists. eexists. split; [reflexivity |]. repeat split.
Qed.

Lemma post_eval : forall loc m glo ev,
  exists t loc',
    evals uo bo O sh_post (mkC loc [] m glo ev)
    = (t, ONext (mkC loc' [sh_out (if is0 (loc 1) then loc 3 else sh_tailr m (loc 2) (u32 (loc 1)) (loc 3))]
                     m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. destruct (is0 (loc 1)); cbv beta iota; eexists; eexists; reflexivity.
Qed.

(* ── the walk ── *)

Section Spec.

Variable m : Z -> Z.
Variable s : Z.
Variable glo0 : Z -> Z.
Variable ev0 : nat.

Lemma rounds_none : u32 (sh_len m s) = 0 -> sh_rounds m s = 0%nat.
Proof. intros E. unfold sh_rounds. rewrite E. reflexivity. Qed.

Lemma rounds_some : 1 <= u32 (sh_len m s) ->
  8 * Z.of_nat (sh_rounds m s) <= u32 (sh_len m s) - 1 < 8 * Z.of_nat (sh_rounds m s) + 8.
Proof.
  intros H. unfold sh_rounds. rewrite Z2Nat.id by (apply Z.div_pos; lia).
  pose proof (Z.div_mod (u32 (sh_len m s) - 1) 8 ltac:(lia)) as D.
  pose proof (Z.mod_pos_bound (u32 (sh_len m s) - 1) 8 ltac:(lia)) as B. lia.
Qed.

Lemma rem_le : 0 <= sh_rem m s <= 8.
Proof.
  unfold sh_rem. pose proof (u32_lt (sh_len m s)) as B.
  destruct (Z.eq_dec (u32 (sh_len m s)) 0) as [E | E].
  - rewrite (rounds_none E), E. cbn. lia.
  - pose proof (rounds_some ltac:(lia)). lia.
Qed.

(* `k` rounds before the walk stops. *)
Definition inv (k : nat) (st : cst) : Prop :=
  exists loc, st = mkC loc [] m glo0 ev0
    /\ loc 0 = s
    /\ u32 (loc 1) = u32 (sh_len m s) - 8 * Z.of_nat (sh_rounds m s - k)
    /\ loc 2 = sh_p s (sh_rounds m s - k)
    /\ loc 3 = sh_fold (sh_rounds m s - k) m s
    /\ (k <= sh_rounds m s)%nat.

Definition walked (o : outcome) : Prop :=
  exists loc, o = OBr 0 (mkC loc [] m glo0 ev0)
    /\ u32 (loc 1) = sh_rem m s /\ loc 2 = sh_p s (sh_rounds m s) /\ loc 3 = sh_fold (sh_rounds m s) m s.

Lemma loop_runs : forall st, inv (sh_rounds m s) st ->
  exists f tr o, run uo bo O f [NLoop 19 false sh_body] st = (tr, o) /\ walked o /\ o <> OFuel.
Proof.
  apply (loop_forward uo bo O 19%nat false sh_body inv walked eq_refl).
  - intros st (loc & -> & L0 & U1 & L2 & L3 & Hk). rewrite Nat.sub_0_r in U1, L2, L3. cbn [with_stk cstk].
    destruct (body_exit loc m glo0 ev0) as (t & Eb).
    { apply Z.ltb_ge. change (u32 8) with 8. rewrite U1. pose proof rem_le as R. unfold sh_rem in R. lia. }
    exists t, (OBr 1 (mkC loc [] m glo0 ev0)). split; [exact Eb |]. split; [intros s1; discriminate |].
    split; [discriminate |]. exists loc. split; [reflexivity |]. split; [exact U1 |]. split; [exact L2 | exact L3].
  - intros k st (loc & -> & L0 & U1 & L2 & L3 & Hk). cbn [with_stk cstk].
    assert (Hi : (sh_rounds m s - k)%nat = S (sh_rounds m s - S k)) by lia.
    pose proof (u32_lt (sh_len m s)) as B.
    assert (HL : 1 <= u32 (sh_len m s)).
    { destruct (Z.eq_dec (u32 (sh_len m s)) 0) as [E | E]; [| lia]. pose proof (rounds_none E). lia. }
    pose proof (rounds_some HL) as R.
    assert (Hn : 9 <= u32 (loc 1) < M32) by (rewrite U1; lia).
    assert (Hlt : (u32 8 <? u32 (loc 1)) = true) by (apply Z.ltb_lt; change (u32 8) with 8; lia).
    destruct (body_more loc m glo0 ev0 Hlt) as (t & loc' & Eb & M0 & M1 & M2 & M3).
    exists t, (mkC loc' [] m glo0 ev0). split; [exact Eb |].
    exists loc'. cbn [with_stk cstk]. split; [reflexivity |]. rewrite Hi.
    split; [rewrite M0; exact L0 |].
    split.
    { rewrite M1, u32_mod. change (u32 8) with 8. rewrite Z.mod_small by lia. rewrite U1. lia. }
    split.
    { rewrite M2, L2. unfold sh_p. rewrite u32_mod. change (u32 8) with 8. rewrite Zplus_mod_idemp_l.
      f_equal. lia. }
    split; [rewrite M3, L3, L2; reflexivity | lia].
Qed.

End Spec.

(* ── the whole routine ── *)

Theorem shash_runs : forall loc m glo ev,
  exists F tr s',
    run uo bo O F sh_tree (mkC loc [] m glo ev) = (tr, ONext s')
    /\ cstk s' = [sh_val m (loc 0)]
    /\ cmem s' = m /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros loc m glo ev.
  destruct (pre_eval loc m glo ev) as (t1 & loc1 & Epre & P0 & P1 & P2 & P3).
  assert (Hinv : inv m (loc 0) glo ev (sh_rounds m (loc 0)) (mkC loc1 [] m glo ev)).
  { exists loc1. split; [reflexivity |]. rewrite Nat.sub_diag.
    split; [exact P0 |]. split; [rewrite P1; lia |].
    split; [rewrite P2; unfold sh_p; change (u32 4) with 4; f_equal; lia |].
    split; [exact P3 | apply Nat.le_refl]. }
  destruct (loop_runs m (loc 0) glo ev _ Hinv) as (fL & tL & oL & EL & (loc2 & -> & W1 & W2 & W3) & HoL).
  destruct (post_eval loc2 m glo ev) as (tp & loc3 & Ep).
  assert (Hpost : forall s2, leave false (cstk (mkC loc1 [] m glo ev)) (OBr 0 (mkC loc2 [] m glo ev)) = ONext s2 ->
            exists f' t2 o2, run uo bo O f' sh_post s2 = (t2, o2) /\ o2 <> OFuel).
  { intros s2 Hl. cbn in Hl. injection Hl as <-.
    exists (S (wts sh_post)), tp. eexists.
    split; [rewrite (evals_run uo bo O (S (wts sh_post)) sh_post _ eq_refl (Nat.lt_succ_diag_r _)); exact Ep
           | discriminate]. }
  destruct (run_block_then uo bo O 17%nat false [NLoop 19 false sh_body] sh_post
              (mkC loc1 [] m glo ev) fL tL _ EL HoL Hpost) as (FB & trB & o' & EB & Ho' & Hm).
  cbn in Hm. destruct Hm as (f' & t2 & Er).
  pose proof (run_evals uo bo O f' sh_post _ t2 o' eq_refl Er Ho') as Ev.
  match type of Ep with _ = ?r => assert (Eq : r = (t2, o')) by (rewrite <- Ep; exact Ev) end.
  injection Eq as _ <-.
  destruct (run_free_then uo bo O sh_pre (NBlock 17 false [NLoop 19 false sh_body] :: sh_post)
              (mkC loc [] m glo ev) t1 (mkC loc1 [] m glo ev) FB trB _ eq_refl Epre EB Ho') as (F & tr & E).
  exists F, tr. eexists. split; [exact E |]. cbn [cstk cmem cglo cev].
  split; [| repeat split].
  unfold sh_val, is0. rewrite W1, W2, W3. reflexivity.
Qed.

Theorem shash_ends : forall f st tr o,
  run uo bo O f sh_tree st = (tr, o) -> cstk st = [] -> o <> OFuel ->
  exists s', o = ONext s'
    /\ cstk s' = [sh_val (cmem st) (cloc st 0)]
    /\ cmem s' = cmem st /\ cglo s' = cglo st /\ cev s' = cev st.
Proof.
  intros f [loc stk m glo ev] tr o E Hs Ho. cbn [cstk] in Hs. subst stk. cbn [cmem cloc cglo cev].
  destruct (shash_runs loc m glo ev) as (F & tr' & s' & E' & Hout).
  destruct (run_one uo bo O f F sh_tree _ tr o tr' _ E Ho E' ltac:(discriminate)) as (_ & ->).
  exists s'. split; [reflexivity | exact Hout].
Qed.

End SHash.

Print Assumptions shash_runs.
Print Assumptions shash_ends.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

Definition module_shashes (wasm : list Z) (f : Z) : Prop := module_tree wasm f = Some sh_tree.

Theorem module_shash_ends : forall wasm f,
  module_shashes wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O st,
    cstk st = [] ->
    (exists F tr s', run uo bo O F tree st = (tr, ONext s'))
    /\ forall fuel tr o, run uo bo O fuel tree st = (tr, o) -> o <> OFuel ->
         exists s', o = ONext s'
           /\ cstk s' = [sh_val bo (cmem st) (cloc st 0)]
           /\ cmem s' = cmem st /\ cglo s' = cglo st /\ cev s' = cev st.
Proof.
  intros wasm f Ht tree Ht' uo bo O st Hs. unfold module_shashes in Ht.
  assert (Et : tree = sh_tree) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - destruct st as [loc stk m glo ev]. cbn [cstk] in Hs. subst stk.
    destruct (shash_runs uo bo O loc m glo ev) as (F & tr & s' & E & _). exists F, tr, s'. exact E.
  - intros fuel tr o E Ho. exact (shash_ends uo bo O fuel st tr o E Hs Ho).
Qed.

Definition shashes_all (wasm : list Z) (fs : list Z) : list (Z * bool) :=
  let MT := module_trees wasm in
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t sh_tree | None => false end)) fs.

Theorem shashes_all_sound : forall wasm fs f,
  In (f, true) (shashes_all wasm fs) -> module_shashes wasm f.
Proof.
  intros wasm fs f H. unfold shashes_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as (f' & E & _). injection E as -> E.
  exact (tab_is wasm f _ E).
Qed.

Print Assumptions module_shash_ends.
Print Assumptions shashes_all_sound.
