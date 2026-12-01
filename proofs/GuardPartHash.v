(* Almide trust spine — the keyed table's two walks over its places, as
   they ship: the routine that puts a key and a value in, and the one that
   looks a key up.

   The table (an open-addressed one: its mask at +12, its count at +16, its
   pairs of eight bytes from +20: a key word and a value word) is walked from
   the place the key starts at, one place on under the mask each round, until
   a place holds the key or holds 0.

   Both hold a loop and no call. They are followed FORWARDS (GuardPartFuel.v):
   the part before the loop and each round by `evals`, the rounds by
   induction on how many are left before the first place the walk stops at.

     hput_runs   when the walk comes to a place it stops at, the routine HAS
                 a run, ending in its return: at the FIRST such place, the
                 value stored there and 0 returned when the place holds the
                 key; the key and the value stored there, the count one more,
                 and 1 returned when it holds 0. Globals and the count of
                 calls as they were.
     hget_runs   the table is the global's value; when that is 0, 0 is
                 returned; else, when the walk comes to a place it stops at:
                 0 when the first such place holds 0, the value word of that
                 place when it holds the key. Memory as it was.
     hput_ends, hget_ends
                 and every run that did not stop for want of fuel is that run
                 (`run_one`).

   PREMISE: that the walk comes to a place it stops at (a table with no
   empty place and without the key is walked for ever; that the table is
   never full is its callers' to keep, and is not said here).

   Where the walk starts is the key under three operations, one of which
   (exclusive or, `bo 115`) the reference run gives no meaning to: the
   theorems hold for whatever it is.

   NOT SAID: that the addresses lie in the module's memory; that the first
   argument (the global's value) is a table. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel.
Import ListNotations.
Open Scope Z_scope.

Definition hput_pre : list node :=
  [NPlain 0 (QGet 0); NPlain 2 (QLoad 40 12); NPlain 5 (QSet 3); NPlain 7 (QGet 1); NPlain 9 (QConst 2);
   NPlain 11 (QBin 118); NPlain 12 (QConst 2654435761); NPlain 18 (QBin 108); NPlain 19 (QTee 4);
   NPlain 21 (QConst 15); NPlain 23 (QBin 118); NPlain 24 (QGet 4); NPlain 26 (QBin 115); NPlain 27 (QGet 3);
   NPlain 29 (QBin 113); NPlain 30 (QSet 4)].

Definition hput_body : list node :=
  [NPlain 34 (QGet 0); NPlain 36 (QGet 4); NPlain 38 (QConst 3); NPlain 40 (QBin 116); NPlain 41 (QBin 106);
   NPlain 42 (QTee 5); NPlain 44 (QLoad 40 20); NPlain 47 (QTee 6); NPlain 49 (QGet 1); NPlain 51 (QBin 70);
   NIf 52 false false [NPlain 54 (QGet 5); NPlain 56 (QGet 2); NPlain 58 (QStore 54 24); NPlain 61 (QConst 0);
                       NReturn 63] [];
   NPlain 65 (QGet 6); NPlain 67 (QUn 69);
   NIf 68 false false [NPlain 70 (QGet 5); NPlain 72 (QGet 1); NPlain 74 (QStore 54 20); NPlain 77 (QGet 5);
                       NPlain 79 (QGet 2); NPlain 81 (QStore 54 24); NPlain 84 (QGet 0); NPlain 86 (QGet 0);
                       NPlain 88 (QLoad 40 16); NPlain 91 (QConst 1); NPlain 93 (QBin 106); NPlain 94 (QStore 54 16);
                       NPlain 97 (QConst 1); NReturn 99] [];
   NPlain 101 (QGet 4); NPlain 103 (QConst 1); NPlain 105 (QBin 106); NPlain 106 (QGet 3); NPlain 108 (QBin 113);
   NPlain 109 (QSet 4); NBr 111 0].

Definition hput_tree : list node := hput_pre ++ [NLoop 32 false hput_body; NPlain 114 (QConst 0)].

(* The look-up: `g` the global that holds the table. *)
Definition hget_pre (g : Z) : list node :=
  [NPlain 0 (QGGet g); NPlain 2 (QTee 1); NPlain 4 (QUn 69);
   NIf 5 false false [NPlain 7 (QConst 0); NReturn 9] [];
   NPlain 11 (QGet 1); NPlain 13 (QLoad 40 12); NPlain 16 (QSet 2); NPlain 18 (QGet 0); NPlain 20 (QConst 2);
   NPlain 22 (QBin 118); NPlain 23 (QConst 2654435761); NPlain 29 (QBin 108); NPlain 30 (QTee 3);
   NPlain 32 (QConst 15); NPlain 34 (QBin 118); NPlain 35 (QGet 3); NPlain 37 (QBin 115); NPlain 38 (QGet 2);
   NPlain 40 (QBin 113); NPlain 41 (QSet 3)].

Definition hget_body : list node :=
  [NPlain 45 (QGet 1); NPlain 47 (QGet 3); NPlain 49 (QConst 3); NPlain 51 (QBin 116); NPlain 52 (QBin 106);
   NPlain 53 (QTee 4); NPlain 55 (QLoad 40 20); NPlain 58 (QTee 5); NPlain 60 (QUn 69);
   NIf 61 false false [NPlain 63 (QConst 0); NReturn 65] [];
   NPlain 67 (QGet 5); NPlain 69 (QGet 0); NPlain 71 (QBin 70);
   NIf 72 false false [NPlain 74 (QGet 4); NPlain 76 (QLoad 40 24); NReturn 79] [];
   NPlain 81 (QGet 3); NPlain 83 (QConst 1); NPlain 85 (QBin 106); NPlain 86 (QGet 2); NPlain 88 (QBin 113);
   NPlain 89 (QSet 3); NBr 91 0].

Definition hget_tree (g : Z) : list node := hget_pre g ++ [NLoop 43 false hget_body; NPlain 94 (QConst 0)].

(* ── the numbers ── *)

(* The table's mask (its room less one), at +12. *)
Definition hmask (m : Z -> Z) (t : Z) : Z := mle m 4 (u32 t + 12).

(* Where the walk starts: the key, shifted and multiplied, mixed with itself
   shifted (the mixing is an operation the reference run gives no meaning
   to: `bo 115`), under the mask. *)
Definition hstart (bo : Z -> Z -> Z -> Z) (m : Z -> Z) (t key : Z) : Z :=
  Z.land
    (u32 (bo 115 (u32 ((u32 (u32 key / 2 ^ (u32 2 mod 32)) * u32 2654435761) mod M32) / 2 ^ (u32 15 mod 32))
                 ((u32 (u32 key / 2 ^ (u32 2 mod 32)) * u32 2654435761) mod M32)))
    (u32 (hmask m t)).

(* The next place: one more, under the mask. *)
Definition hnext (mask h : Z) : Z := Z.land (u32 ((u32 h + u32 1) mod M32)) (u32 mask).

(* The pair at place `h`: eight bytes from the table's address and eight
   times `h` (as 32 bits hold it); its key word at +20, its value word at +24. *)
Definition hslot (t h : Z) : Z := (u32 t + u32 ((u32 h * 2 ^ (u32 3 mod 32)) mod M32)) mod M32.
Definition hkey (m : Z -> Z) (t h : Z) : Z := mle m 4 (u32 (hslot t h) + 20).

(* A new pair written at place `h`, and the table's count (at +16) one more. *)
Definition hput_new (m : Z -> Z) (t h key val : Z) : Z -> Z :=
  let M2 := mstore (mstore m 4 (u32 (hslot t h) + 20) key) 4 (u32 (hslot t h) + 24) val in
  mstore M2 4 (u32 t + 16) ((u32 (mle M2 4 (u32 t + 16)) + u32 1) mod M32).

Section H.
Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 hput_pre hput_body node_run no_body pstep1 snd fst cstk cloc cmem
    cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at
    arity results app map seq skipn firstn length Nat.leb upd_loc orb andb
    hget_pre hget_body hmask hstart hnext hslot hkey hput_new].

Lemma pre_eval : forall loc m glo ev,
  exists t loc', evals uo bo O hput_pre (mkC loc [] m glo ev) = (t, ONext (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = loc 1 /\ loc' 2 = loc 2 /\ loc' 3 = hmask m (loc 0)
    /\ loc' 4 = hstart bo m (loc 0) (loc 1).
Proof. intros loc m glo ev. ev_norm. eexists. eexists. split; [reflexivity |]. repeat split. Qed.

Lemma body_found : forall loc m glo ev,
  (u32 (hkey m (loc 0) (loc 4)) =? u32 (loc 1)) = true ->
  exists t loc',
    evals uo bo O hput_body (mkC loc [] m glo ev)
    = (t, ORet (mkC loc' [0] (mstore m 4 (u32 (hslot (loc 0) (loc 4)) + 24) (loc 2)) glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. eexists. reflexivity.
Qed.

Lemma body_empty : forall loc m glo ev,
  (u32 (hkey m (loc 0) (loc 4)) =? u32 (loc 1)) = false ->
  (u32 (hkey m (loc 0) (loc 4)) =? 0) = true ->
  exists t loc',
    evals uo bo O hput_body (mkC loc [] m glo ev)
    = (t, ORet (mkC loc' [1] (hput_new m (loc 0) (loc 4) (loc 1) (loc 2)) glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (is0 0) with true. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. eexists. reflexivity.
Qed.

Lemma body_next : forall loc m glo ev,
  (u32 (hkey m (loc 0) (loc 4)) =? u32 (loc 1)) = false ->
  (u32 (hkey m (loc 0) (loc 4)) =? 0) = false ->
  exists t loc',
    evals uo bo O hput_body (mkC loc [] m glo ev) = (t, OBr 0 (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = loc 1 /\ loc' 2 = loc 2 /\ loc' 3 = loc 3
    /\ loc' 4 = hnext (loc 3) (loc 4).
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (is0 0) with true. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 0) with true. cbv beta iota.
  eexists. eexists. split; [reflexivity |]. repeat split.
Qed.

(* The look-up's part before the loop, and one round of its loop. *)
Lemma gpre_null : forall g loc m glo ev,
  (u32 (glo g) =? 0) = true ->
  exists t loc', evals uo bo O (hget_pre g) (mkC loc [] m glo ev) = (t, ORet (mkC loc' [0] m glo ev)).
Proof.
  intros g loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. eexists. reflexivity.
Qed.

Lemma gpre_eval : forall g loc m glo ev,
  (u32 (glo g) =? 0) = false ->
  exists t loc', evals uo bo O (hget_pre g) (mkC loc [] m glo ev) = (t, ONext (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = glo g /\ loc' 2 = hmask m (glo g)
    /\ loc' 3 = hstart bo m (glo g) (loc 0).
Proof.
  intros g loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 0) with true. cbv beta iota.
  eexists. eexists. split; [reflexivity |]. repeat split.
Qed.

Lemma gbody_empty : forall loc m glo ev,
  (u32 (hkey m (loc 1) (loc 3)) =? 0) = true ->
  exists t loc', evals uo bo O hget_body (mkC loc [] m glo ev) = (t, ORet (mkC loc' [0] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. eexists. reflexivity.
Qed.

Lemma gbody_found : forall loc m glo ev,
  (u32 (hkey m (loc 1) (loc 3)) =? 0) = false ->
  (u32 (hkey m (loc 1) (loc 3)) =? u32 (loc 0)) = true ->
  exists t loc',
    evals uo bo O hget_body (mkC loc [] m glo ev)
    = (t, ORet (mkC loc' [mle m 4 (u32 (hslot (loc 1) (loc 3)) + 24)] m glo ev)).
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (is0 0) with true. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. eexists. reflexivity.
Qed.

Lemma gbody_next : forall loc m glo ev,
  (u32 (hkey m (loc 1) (loc 3)) =? 0) = false ->
  (u32 (hkey m (loc 1) (loc 3)) =? u32 (loc 0)) = false ->
  exists t loc',
    evals uo bo O hget_body (mkC loc [] m glo ev) = (t, OBr 0 (mkC loc' [] m glo ev))
    /\ loc' 0 = loc 0 /\ loc' 1 = loc 1 /\ loc' 2 = loc 2 /\ loc' 3 = hnext (loc 2) (loc 3).
Proof.
  intros loc m glo ev. ev_norm. intros H H2. rewrite H. cbv beta iota. change (is0 0) with true. cbv beta iota.
  rewrite H2. cbv beta iota. change (is0 0) with true. cbv beta iota.
  eexists. eexists. split; [reflexivity |]. repeat split.
Qed.

(* A list whose first instruction's run ends otherwise than at its end. *)
Lemma run_head_stop : forall f n rest s t o,
  run uo bo O f [n] s = (t, o) -> (forall s1, o <> ONext s1) -> o <> OFuel ->
  run uo bo O f (n :: rest) s = (t, o).
Proof.
  intros f n rest s t o E Hn Ho. destruct f as [|f]; [cbn [run] in E; injection E as _ <-; exfalso; exact (Ho eq_refl) |].
  cbn [run] in E |- *. destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1].
  destruct o1 as [s' | l s' | s' | |]; try exact E.
  destruct (run uo bo O f [] s') as [t2 o2] eqn:E2.
  destruct f as [|f]; cbn [run] in E2; injection E2 as <- <-; injection E as _ <-.
  - exfalso. exact (Ho eq_refl).
  - exfalso. exact (Hn s' eq_refl).
Qed.

(* ── the walk over the table's places ── *)

Section Spec.

Variable m : Z -> Z.
Variable t key val : Z.
Variable glo0 : Z -> Z.
Variable ev0 : nat.

(* The walk stops at a place whose key word is the key, or is 0. *)
Definition hit (h : Z) : bool := (u32 (hkey m t h) =? u32 key) || (u32 (hkey m t h) =? 0).

Fixpoint hiter (n : nat) (h : Z) : Z :=
  match n with
  | 0%nat => h
  | S n' => hiter n' (hnext (hmask m t) h)
  end.

Lemma hiter_S : forall n h, hiter (S n) h = hnext (hmask m t) (hiter n h).
Proof. induction n as [|n IH]; intros h; [reflexivity |]. cbn [hiter] in IH |- *. rewrite IH. reflexivity. Qed.

(* `d` is the first place of the walk from `h` that it stops at. *)
Definition first_hit (h : Z) (d : nat) : Prop :=
  hit (hiter d h) = true /\ forall j, (j < d)%nat -> hit (hiter j h) = false.

Lemma first_hit_exists : forall n h, hit (hiter n h) = true -> exists d, first_hit h d.
Proof.
  induction n as [|n IH]; intros h Hn.
  - exists 0%nat. split; [exact Hn | intros j Hj; lia].
  - destruct (hit h) eqn:E.
    + exists 0%nat. split; [exact E | intros j Hj; lia].
    + cbn [hiter] in Hn. destruct (IH _ Hn) as (d & Hd & Hlt).
      exists (S d). split; [exact Hd |].
      intros j Hj. destruct j as [|j]; [exact E | cbn [hiter]; apply Hlt; lia].
Qed.

Variable d : nat.
Variable h0 : Z.
Hypothesis Hd : first_hit h0 d.

(* `k` rounds before the one the walk stops in. *)
Definition inv (k : nat) (s : cst) : Prop :=
  exists loc, s = mkC loc [] m glo0 ev0
    /\ loc 0 = t /\ loc 1 = key /\ loc 2 = val /\ loc 3 = hmask m t
    /\ loc 4 = hiter (d - k) h0 /\ (k <= d)%nat.

(* What the routine leaves: at the place the walk stops at. *)
Definition hput_res (s' : cst) : Prop :=
  (if u32 (hkey m t (hiter d h0)) =? u32 key
   then cstk s' = [0] /\ cmem s' = mstore m 4 (u32 (hslot t (hiter d h0)) + 24) val
   else cstk s' = [1] /\ cmem s' = hput_new m t (hiter d h0) key val)
  /\ cglo s' = glo0 /\ cev s' = ev0.

Definition stopped (o : outcome) : Prop := exists s', o = ORet s' /\ hput_res s'.

Lemma loop_runs : forall s, inv d s ->
  exists f tr o, run uo bo O f [NLoop 32 false hput_body] s = (tr, o) /\ stopped o /\ o <> OFuel.
Proof.
  destruct Hd as [Hhit Hmiss].
  apply (loop_forward uo bo O 32%nat false hput_body inv stopped eq_refl).
  - (* the round the walk stops in *)
    intros s (loc & -> & L0 & L1 & L2 & L3 & L4 & Hk). rewrite Nat.sub_0_r in L4. cbn [with_stk cstk].
    unfold hit in Hhit.
    destruct (u32 (hkey m t (hiter d h0)) =? u32 key) eqn:E.
    + destruct (body_found loc m glo0 ev0 ltac:(rewrite L0, L1, L4; exact E)) as (tb & loc' & Eb).
      rewrite L0, L2, L4 in Eb.
      eexists. eexists. split; [exact Eb |]. split; [intros s1; discriminate |]. split; [discriminate |].
      eexists. split; [reflexivity |]. unfold hput_res. rewrite E. repeat split.
    + cbn [orb] in Hhit.
      destruct (body_empty loc m glo0 ev0 ltac:(rewrite L0, L1, L4; exact E) ltac:(rewrite L0, L4; exact Hhit))
        as (tb & loc' & Eb).
      rewrite L0, L1, L2, L4 in Eb.
      eexists. eexists. split; [exact Eb |]. split; [intros s1; discriminate |]. split; [discriminate |].
      eexists. split; [reflexivity |]. unfold hput_res. rewrite E. repeat split.
  - (* a round before it *)
    intros k s (loc & -> & L0 & L1 & L2 & L3 & L4 & Hk). cbn [with_stk cstk].
    pose proof (Hmiss (d - S k)%nat ltac:(lia)) as Hm. unfold hit in Hm.
    apply orb_false_iff in Hm. destruct Hm as [Hm1 Hm2].
    destruct (body_next loc m glo0 ev0 ltac:(rewrite L0, L1, L4; exact Hm1) ltac:(rewrite L0, L4; exact Hm2))
      as (tb & loc' & Eb & M0 & M1 & M2 & M3 & M4).
    exists tb, (mkC loc' [] m glo0 ev0). split; [exact Eb |].
    exists loc'. cbn [with_stk cstk]. split; [reflexivity |].
    rewrite M0, M1, M2, M3, M4, L0, L1, L2, L3, L4. repeat split; try lia.
    rewrite <- hiter_S. f_equal. lia.
Qed.

(* The look-up's rounds: its locals are the key, the table, the mask, the place. *)
Definition ginv (k : nat) (s : cst) : Prop :=
  exists loc, s = mkC loc [] m glo0 ev0
    /\ loc 0 = key /\ loc 1 = t /\ loc 2 = hmask m t
    /\ loc 3 = hiter (d - k) h0 /\ (k <= d)%nat.

Definition hget_res (s' : cst) : Prop :=
  (if u32 (hkey m t (hiter d h0)) =? 0
   then cstk s' = [0]
   else cstk s' = [mle m 4 (u32 (hslot t (hiter d h0)) + 24)])
  /\ cmem s' = m /\ cglo s' = glo0 /\ cev s' = ev0.

Definition gstopped (o : outcome) : Prop := exists s', o = ORet s' /\ hget_res s'.

Lemma gloop_runs : forall s, ginv d s ->
  exists f tr o, run uo bo O f [NLoop 43 false hget_body] s = (tr, o) /\ gstopped o /\ o <> OFuel.
Proof.
  destruct Hd as [Hhit Hmiss].
  apply (loop_forward uo bo O 43%nat false hget_body ginv gstopped eq_refl).
  - intros s (loc & -> & L0 & L1 & L2 & L3 & Hk). rewrite Nat.sub_0_r in L3. cbn [with_stk cstk].
    unfold hit in Hhit.
    destruct (u32 (hkey m t (hiter d h0)) =? 0) eqn:E.
    + destruct (gbody_empty loc m glo0 ev0 ltac:(rewrite L1, L3; exact E)) as (tb & loc' & Eb).
      eexists. eexists. split; [exact Eb |]. split; [intros s1; discriminate |]. split; [discriminate |].
      eexists. split; [reflexivity |]. unfold hget_res. rewrite E. repeat split.
    + rewrite orb_false_r in Hhit.
      destruct (gbody_found loc m glo0 ev0 ltac:(rewrite L1, L3; exact E) ltac:(rewrite L0, L1, L3; exact Hhit))
        as (tb & loc' & Eb).
      rewrite L1, L3 in Eb.
      eexists. eexists. split; [exact Eb |]. split; [intros s1; discriminate |]. split; [discriminate |].
      eexists. split; [reflexivity |]. unfold hget_res. rewrite E. repeat split.
  - intros k s (loc & -> & L0 & L1 & L2 & L3 & Hk). cbn [with_stk cstk].
    pose proof (Hmiss (d - S k)%nat ltac:(lia)) as Hm. unfold hit in Hm.
    apply orb_false_iff in Hm. destruct Hm as [Hm1 Hm2].
    destruct (gbody_next loc m glo0 ev0 ltac:(rewrite L1, L3; exact Hm2) ltac:(rewrite L0, L1, L3; exact Hm1))
      as (tb & loc' & Eb & M0 & M1 & M2 & M3).
    exists tb, (mkC loc' [] m glo0 ev0). split; [exact Eb |].
    exists loc'. cbn [with_stk cstk]. split; [reflexivity |].
    rewrite M0, M1, M2, M3, L0, L1, L2, L3. repeat split; try lia.
    rewrite <- hiter_S. f_equal. lia.
Qed.

End Spec.

(* ── the whole routine ── *)

(* From an empty stack, when the walk from the place the key starts at comes
   to a place it stops at: the routine HAS a run, which ends in its return --
   at the FIRST such place, the value stored there and 0 returned when the
   place holds the key; the key and the value stored there, the count one
   more and 1 returned when it is empty -- globals and the count of calls as
   they were. *)
Theorem hput_runs : forall loc m glo ev n,
  hit m (loc 0) (loc 1) (hiter m (loc 0) n (hstart bo m (loc 0) (loc 1))) = true ->
  exists F tr s' d,
    run uo bo O F hput_tree (mkC loc [] m glo ev) = (tr, ORet s')
    /\ first_hit m (loc 0) (loc 1) (hstart bo m (loc 0) (loc 1)) d
    /\ hput_res m (loc 0) (loc 1) (loc 2) glo ev d (hstart bo m (loc 0) (loc 1)) s'.
Proof.
  intros loc m glo ev n Hn.
  destruct (first_hit_exists m (loc 0) (loc 1) n _ Hn) as (d & Hd).
  destruct (pre_eval loc m glo ev) as (t1 & loc1 & Epre & P0 & P1 & P2 & P3 & P4).
  assert (Hinv : inv m (loc 0) (loc 1) (loc 2) glo ev d (hstart bo m (loc 0) (loc 1)) d (mkC loc1 [] m glo ev)).
  { exists loc1. split; [reflexivity |]. rewrite Nat.sub_diag. repeat split; try assumption. apply Nat.le_refl. }
  destruct (loop_runs m (loc 0) (loc 1) (loc 2) glo ev d _ Hd _ Hinv) as (fL & tL & oL & EL & (s' & -> & Hres) & HoL).
  pose proof (run_head_stop fL _ [NPlain 114 (QConst 0)] _ tL _ EL ltac:(intros s1; discriminate) HoL) as EL'.
  destruct (run_free_then uo bo O hput_pre [NLoop 32 false hput_body; NPlain 114 (QConst 0)]
              (mkC loc [] m glo ev) t1 (mkC loc1 [] m glo ev) fL tL _ eq_refl Epre EL' HoL) as (F & tr & E).
  exists F, tr, s', d. split; [exact E |]. split; [exact Hd | exact Hres].
Qed.

(* Every run that did not stop for want of fuel is that one. *)
Theorem hput_ends : forall f s tr o n,
  run uo bo O f hput_tree s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  hit (cmem s) (cloc s 0) (cloc s 1)
      (hiter (cmem s) (cloc s 0) n (hstart bo (cmem s) (cloc s 0) (cloc s 1))) = true ->
  exists s' d,
    o = ORet s'
    /\ first_hit (cmem s) (cloc s 0) (cloc s 1) (hstart bo (cmem s) (cloc s 0) (cloc s 1)) d
    /\ hput_res (cmem s) (cloc s 0) (cloc s 1) (cloc s 2) (cglo s) (cev s) d
                (hstart bo (cmem s) (cloc s 0) (cloc s 1)) s'.
Proof.
  intros f [loc stk m glo ev] tr o n E Hs Ho Hn. cbn [cstk] in Hs. subst stk. cbn [cmem cloc cglo cev] in *.
  destruct (hput_runs loc m glo ev n Hn) as (F & tr' & s' & d & E' & Hd & Hres).
  destruct (run_one uo bo O f F hput_tree _ tr o tr' _ E Ho E' ltac:(discriminate)) as (_ & ->).
  exists s', d. split; [reflexivity |]. split; assumption.
Qed.

(* The look-up. *)
Definition hget_out (g : Z) (loc m glo : Z -> Z) (ev : nat) (s' : cst) : Prop :=
  if u32 (glo g) =? 0
  then cstk s' = [0] /\ cmem s' = m /\ cglo s' = glo /\ cev s' = ev
  else exists d, first_hit m (glo g) (loc 0) (hstart bo m (glo g) (loc 0)) d
                 /\ hget_res m (glo g) glo ev d (hstart bo m (glo g) (loc 0)) s'.

Theorem hget_runs : forall g loc m glo ev n,
  (u32 (glo g) =? 0) = true
  \/ hit m (glo g) (loc 0) (hiter m (glo g) n (hstart bo m (glo g) (loc 0))) = true ->
  exists F tr s', run uo bo O F (hget_tree g) (mkC loc [] m glo ev) = (tr, ORet s') /\ hget_out g loc m glo ev s'.
Proof.
  intros g loc m glo ev n Hn. unfold hget_out.
  destruct (u32 (glo g) =? 0) eqn:E0.
  - destruct (gpre_null g loc m glo ev E0) as (t1 & loc1 & Epre).
    destruct (run_free_stop uo bo O (hget_pre g) [NLoop 43 false hget_body; NPlain 94 (QConst 0)]
                (mkC loc [] m glo ev) t1 _ eq_refl Epre ltac:(intros s1; discriminate) ltac:(discriminate))
      as (F & E).
    exists F, t1. eexists. split; [exact E |]. repeat split.
  - destruct Hn as [Hn | Hn]; [discriminate Hn |].
    destruct (first_hit_exists m (glo g) (loc 0) n _ Hn) as (d & Hd).
    destruct (gpre_eval g loc m glo ev E0) as (t1 & loc1 & Epre & P0 & P1 & P2 & P3).
    assert (Hinv : ginv m (glo g) (loc 0) glo ev d (hstart bo m (glo g) (loc 0)) d (mkC loc1 [] m glo ev)).
    { exists loc1. split; [reflexivity |]. rewrite Nat.sub_diag. repeat split; try assumption. apply Nat.le_refl. }
    destruct (gloop_runs m (glo g) (loc 0) glo ev d _ Hd _ Hinv) as (fL & tL & oL & EL & (s' & -> & Hres) & HoL).
    pose proof (run_head_stop fL _ [NPlain 94 (QConst 0)] _ tL _ EL ltac:(intros s1; discriminate) HoL) as EL'.
    destruct (run_free_then uo bo O (hget_pre g) [NLoop 43 false hget_body; NPlain 94 (QConst 0)]
                (mkC loc [] m glo ev) t1 (mkC loc1 [] m glo ev) fL tL _ eq_refl Epre EL' HoL) as (F & tr & E).
    exists F, tr, s'. split; [exact E |]. exists d. split; [exact Hd | exact Hres].
Qed.

Theorem hget_ends : forall g f s tr o n,
  run uo bo O f (hget_tree g) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  (u32 (cglo s g) =? 0) = true
  \/ hit (cmem s) (cglo s g) (cloc s 0)
         (hiter (cmem s) (cglo s g) n (hstart bo (cmem s) (cglo s g) (cloc s 0))) = true ->
  exists s', o = ORet s' /\ hget_out g (cloc s) (cmem s) (cglo s) (cev s) s'.
Proof.
  intros g f [loc stk m glo ev] tr o n E Hs Ho Hn. cbn [cstk] in Hs. subst stk. cbn [cmem cloc cglo cev] in *.
  destruct (hget_runs g loc m glo ev n Hn) as (F & tr' & s' & E' & Hout).
  destruct (run_one uo bo O f F (hget_tree g) _ tr o tr' _ E Ho E' ltac:(discriminate)) as (_ & ->).
  exists s'. split; [reflexivity | exact Hout].
Qed.

End H.

Print Assumptions hput_runs.
Print Assumptions hput_ends.
Print Assumptions hget_runs.
Print Assumptions hget_ends.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Definition module_hputs (wasm : list Z) (f : Z) : Prop := module_tree wasm f = Some hput_tree.
Definition module_hgets (wasm : list Z) (f g : Z) : Prop := module_tree wasm f = Some (hget_tree g).

(* Of a function of the module that IS the routine that puts a pair in: when
   the walk comes to a place it stops at, its tree has a run, and every run
   from an empty stack that did not stop for want of fuel ends as
   `hput_res` says. *)
Theorem module_hput_ends : forall wasm f,
  module_hputs wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O s n,
    cstk s = [] ->
    hit (cmem s) (cloc s 0) (cloc s 1)
        (hiter (cmem s) (cloc s 0) n (hstart bo (cmem s) (cloc s 0) (cloc s 1))) = true ->
    (exists F tr s', run uo bo O F tree s = (tr, ORet s'))
    /\ forall fuel tr o, run uo bo O fuel tree s = (tr, o) -> o <> OFuel ->
         exists s' d,
           o = ORet s'
           /\ first_hit (cmem s) (cloc s 0) (cloc s 1) (hstart bo (cmem s) (cloc s 0) (cloc s 1)) d
           /\ hput_res (cmem s) (cloc s 0) (cloc s 1) (cloc s 2) (cglo s) (cev s) d
                       (hstart bo (cmem s) (cloc s 0) (cloc s 1)) s'.
Proof.
  intros wasm f Ht tree Ht' uo bo O s n Hs Hn. unfold module_hputs in Ht.
  assert (Et : tree = hput_tree) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - destruct s as [loc stk m glo ev]. cbn [cstk] in Hs. subst stk. cbn [cmem cloc] in Hn.
    destruct (hput_runs uo bo O loc m glo ev n Hn) as (F & tr & s' & d & E & _).
    exists F, tr, s'. exact E.
  - intros fuel tr o E Ho. exact (hput_ends uo bo O fuel s tr o n E Hs Ho Hn).
Qed.

Theorem module_hget_ends : forall wasm f g,
  module_hgets wasm f g ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O s n,
    cstk s = [] ->
    (u32 (cglo s g) =? 0) = true
    \/ hit (cmem s) (cglo s g) (cloc s 0)
           (hiter (cmem s) (cglo s g) n (hstart bo (cmem s) (cglo s g) (cloc s 0))) = true ->
    (exists F tr s', run uo bo O F tree s = (tr, ORet s'))
    /\ forall fuel tr o, run uo bo O fuel tree s = (tr, o) -> o <> OFuel ->
         exists s', o = ORet s' /\ hget_out bo g (cloc s) (cmem s) (cglo s) (cev s) s'.
Proof.
  intros wasm f g Ht tree Ht' uo bo O s n Hs Hn. unfold module_hgets in Ht.
  assert (Et : tree = hget_tree g) by (rewrite Ht in Ht'; congruence). subst tree. split.
  - destruct s as [loc stk m glo ev]. cbn [cstk] in Hs. subst stk. cbn [cmem cloc cglo] in Hn.
    destruct (hget_runs uo bo O g loc m glo ev n Hn) as (F & tr & s' & E & _).
    exists F, tr, s'. exact E.
  - intros fuel tr o E Ho. exact (hget_ends uo bo O g fuel s tr o n E Hs Ho Hn).
Qed.

(* Which of the listed functions of a module are the two routines. *)
Definition hputs_all (wasm : list Z) (fs : list Z) : list (Z * bool) :=
  let MT := module_trees wasm in
  map (fun f => (f, (0 <=? f) && match tab MT f with Some t => tree_eqb t hput_tree | None => false end)) fs.

Definition hgets_all (wasm : list Z) (cs : list (Z * Z)) : list (Z * Z * bool) :=
  let MT := module_trees wasm in
  map (fun c => (fst c, snd c,
                 (0 <=? fst c) && match tab MT (fst c) with
                                  | Some t => tree_eqb t (hget_tree (snd c))
                                  | None => false
                                  end)) cs.

Theorem hputs_all_sound : forall wasm fs f,
  In (f, true) (hputs_all wasm fs) -> module_hputs wasm f.
Proof.
  intros wasm fs f H. unfold hputs_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as (f' & E & _). injection E as -> E.
  exact (tab_is wasm f _ E).
Qed.

Theorem hgets_all_sound : forall wasm cs f g,
  In (f, g, true) (hgets_all wasm cs) -> module_hgets wasm f g.
Proof.
  intros wasm cs f g H. unfold hgets_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([f' g'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  exact (tab_is wasm f _ E).
Qed.

Print Assumptions module_hput_ends.
Print Assumptions module_hget_ends.
Print Assumptions hputs_all_sound.
Print Assumptions hgets_all_sound.
