(* Almide trust spine — the keyed table's tree WITH ITS ROOM: the routine that
   puts an entry's key writes only inside the block the table was asked the
   allocator for, on both of its paths, in one statement.

   GuardPartInsFrame.v's `mset_frame` confines the writes to "slots 0 to the
   count and one". Nothing there ties those slots to the block the table
   lies in: a table whose room is 0 meets `tab_ok`, and putting a key in it
   writes slot 1 -- sixteen bytes past the forty the allocator was asked for
   -- with every theorem of that file true. Here the room is in the premise.

   The table at `t` holds its room at +32; the block it was asked for is 24
   bytes from +12 and sixteen for each slot 0 .. room (`inblock room t`).

     tab_room c t m   `tab_ok c t m` (the count word is c; the child words of
                      slots 0 .. c and the root word are c or less), the
                      count is no more than the room, and the room is one or
                      more.

     mset_room        the routine that puts an entry's key, its call of the
                      insert routine followed, from `tab_room c t` of the
                      memory it was called in, the table's block lying in the
                      address space:
                      - when there is room: it ends with `tab_room (c + 1) t`
                        and `t` returned, and no byte outside the table's
                        block is written;
                      - when there is none (then the room IS the count): with
                        `r` the block the allocator answered -- lying in the
                        address space for twice the room -- if the allocator
                        left the old table's bytes as they were and the call
                        that gives the old table up left the new table's, it
                        ends with `tab_room (c + 1) r`, `r` returned, the
                        room word twice what it was, every word of the new
                        table but its room the old table's word for word
                        before the insertion, and after the call that gives
                        the old table up no byte outside the new block --
                        the block of the size asked for (`ms_size_block`) --
                        is written.
     new_tab_room     the table the routine of GuardPartMNew.v makes, when it
                      is called with a room of one or more and the block lies
                      in the address space: `tab_room 0`, its room word the
                      room, no byte outside the block asked for written
                      (`mn_size_block`).

   So `tab_room` is met by the table that routine makes with a room of one or
   more, kept by the routine that puts a key on both paths, and under it
   every write of that routine lies in the block the allocator was asked for.

   NOT SAID: that the room handed to the routine that makes a table is one
   or more (it does not refuse 0; the compiler's two callers hand 16 or
   more, which is the compiler's source, not a statement here); what the
   allocator and the call that gives a block up do (premises); that the
   block the allocator answers is of the size asked for; which child word
   holds what; slot 0; that an execution is there at all. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv GuardPartFuel
  GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame GuardPartMNew.
Import ListNotations.
Open Scope Z_scope.

(* The block of a table with room `cap`: 24 bytes from +12, and slots 0 .. cap. *)
Definition inblock (cap t a : Z) : Prop := u32 t + 12 <= a < u32 t + 36 + 16 * (cap + 1).

Definition tab_room (c t : Z) (m : Z -> Z) : Prop :=
  tab_ok c t m /\ c <= ms_cap m t /\ 1 <= ms_cap m t.

(* ── the sizes asked for ── *)

(* 24 and sixteen for each of `x` and one, as the routines compute it. *)
Lemma size_is : forall x, 24 + 16 * (u32 x + 1) < M32 ->
  u32 (add32 24 (shl32 (add32 x 1) 4)) = 24 + 16 * (u32 x + 1).
Proof.
  intros x H. pose proof (u32_range x) as Bx.
  unfold add32, shl32. change (u32 1) with 1. change (u32 24) with 24. change (2 ^ (u32 4 mod 32)) with 16.
  rewrite (Z.mod_small (u32 x + 1) M32) by lia.
  assert (U1 : u32 (u32 x + 1) = u32 x + 1) by (unfold u32 at 1; apply Z.mod_small; lia). rewrite U1.
  rewrite (Z.mod_small ((u32 x + 1) * 16) M32) by lia.
  assert (U2 : u32 ((u32 x + 1) * 16) = (u32 x + 1) * 16) by (unfold u32 at 1; apply Z.mod_small; lia).
  rewrite U2. rewrite (Z.mod_small (24 + (u32 x + 1) * 16) M32) by lia.
  unfold u32 at 1. rewrite Z.mod_small by lia. lia.
Qed.

Lemma twice_is : forall c, 0 <= c -> 2 * c < M32 -> u32 (shl32 c 1) = 2 * c.
Proof.
  intros c H0 H. unfold shl32. change (2 ^ (u32 1 mod 32)) with 2.
  assert (Uc : u32 c = c) by (unfold u32; apply Z.mod_small; lia). rewrite Uc.
  unfold u32. rewrite Z.mod_mod by (unfold M32; lia). rewrite Z.mod_small by lia. lia.
Qed.

(* What the routine that makes a table asks for is the table's block. *)
Lemma mn_size_block : forall cap r, arr_fits (u32 cap) r ->
  u32 (mn_size cap) = 24 + 16 * (u32 cap + 1).
Proof.
  intros cap r H. unfold arr_fits in H. pose proof (u32_range r) as Br.
  unfold mn_size. apply size_is. lia.
Qed.

(* What the routine that puts a key asks for, growing a table whose room is
   `c`, is the block of a table with room twice `c`. *)
Lemma ms_size_block : forall m t r c, ms_cap m t = c -> 0 <= c -> arr_fits (2 * c) r ->
  u32 (ms_size m t) = 24 + 16 * (2 * c + 1).
Proof.
  intros m t r c Ec H0 H. unfold arr_fits in H. pose proof (u32_range r) as Br.
  unfold ms_size. rewrite Ec.
  pose proof (twice_is c H0 ltac:(lia)) as T.
  rewrite size_is; rewrite T; lia.
Qed.

(* ── the table the routine of GuardPartMNew.v makes ── *)

Theorem new_tab_room : forall M r cap, 1 <= u32 cap -> arr_fits (u32 cap) r ->
  tab_room 0 r (mn_mem M r cap)
  /\ ms_cap (mn_mem M r cap) r = u32 cap
  /\ (forall a, ~ inblock (u32 cap) r a -> mn_mem M r cap a = M a).
Proof.
  intros M r cap H1 HB. pose proof (u32_range r) as Br. pose proof HB as HB'. unfold arr_fits in HB'.
  destruct (new_tab_ok M r cap ltac:(lia)) as (T & Ecap & Out).
  assert (Ec : ms_cap (mn_mem M r cap) r = u32 cap) by (unfold ms_cap; exact Ecap).
  split; [| split; [exact Ec |]].
  - split; [exact T |]. rewrite Ec. lia.
  - intros a Ha. apply Out. unfold inblock in Ha. lia.
Qed.

Print Assumptions new_tab_room.

Section Room.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable f cmp bal ra rb : Z.
Variable tc : list node.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some tc.
Hypothesis Hq : quiet tc = true.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.

Theorem mset_room : forall rhom fm al dc d Or fuel s tr o,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  forall c, tab_room c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
  if ms_room (cmem s) (cloc s 0) then
    tab_room (c + 1) (cloc s 0) (cmem s') /\ cstk s' = [cloc s 0]
    /\ (forall a, ~ inblock (ms_cap (cmem s) (cloc s 0)) (cloc s 0) a -> cmem s' a = cmem s a)
  else
    ms_cap (cmem s) (cloc s 0) = c
    /\ (arr_fits (2 * c) (oval Or (cev s) 0%nat) ->
        (forall x, inblock c (cloc s 0) x -> omem Or (cev s) x = cmem s x) ->
        (forall x, inblock c (oval Or (cev s) 0%nat) x ->
           omem Or (S (cev s)) x = ms_grown (omem Or (cev s)) (cmem s) (cloc s 0) (oval Or (cev s) 0%nat) x) ->
        tab_room (c + 1) (oval Or (cev s) 0%nat) (cmem s') /\ cstk s' = [oval Or (cev s) 0%nat]
        /\ ms_cap (cmem s') (oval Or (cev s) 0%nat) = 2 * c
        /\ (forall a, ~ inblock (2 * c) (oval Or (cev s) 0%nat) a -> cmem s' a = omem Or (S (cev s)) a)
        /\ (forall off, 12 <= off -> off + 4 <= 36 + 16 * (c + 1) -> off + 4 <= 32 \/ 36 <= off ->
              word (omem Or (S (cev s))) (u32 (oval Or (cev s) 0%nat) + off) = word (cmem s) (u32 (cloc s 0) + off))).
Proof using Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0.
  intros rhom fm al dc d Or fuel s tr o Hm He Hs s' Hs' c ((Ec & K & Hroot) & Hle & H1) HB.
  pose proof (mset_frame uo bo trees tbl f cmp bal ra rb tc rhof rhob Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0
                rhom fm al dc d Or fuel s tr o Hm He Hs s' Hs') as F.
  cbv zeta in F.
  set (t := cloc s 0) in *. set (m := cmem s) in *.
  pose proof (u32_range t) as Bt.
  pose proof (word_range m (u32 t + 28)) as Rc. rewrite Ec in Rc.
  pose proof (word_range m (u32 t + 32)) as Rcap. fold (ms_cap m t) in Rcap.
  pose proof HB as HB'. unfold arr_fits in HB'.
  assert (Uc : u32 c = c) by (unfold u32; apply Z.mod_small; exact Rc).
  assert (Ucap : u32 (ms_cap m t) = ms_cap m t) by (unfold u32; apply Z.mod_small; exact Rcap).
  assert (Eroom : ms_room m t = (c <? ms_cap m t)).
  { unfold ms_room, ms_count. rewrite Ec, Uc, Ucap. reflexivity. }
  rewrite Eroom in F |- *.
  destruct (Z.ltb_spec c (ms_cap m t)) as [Hlt | Hge].
  - (* there is room *)
    assert (HB1 : arr_fits (c + 1) t) by (unfold arr_fits; lia).
    destruct (F c (conj Ec (conj K Hroot)) HB1) as (T' & Fr & Hst).
    assert (Ecap' : ms_cap (cmem s') t = ms_cap m t).
    { unfold ms_cap. apply word_ext. intros x Hx. apply Fr; unfold inarr; lia. }
    split; [| split; [exact Hst |]].
    + split; [exact T' |]. rewrite Ecap'. lia.
    + intros a Ha. unfold inblock in Ha. apply Fr; unfold inarr; lia.
  - (* the table is full: the room is the count *)
    assert (Ecap : ms_cap m t = c) by lia.
    split; [exact Ecap |].
    set (r := oval Or (cev s) 0%nat) in *. set (A := omem Or (cev s)) in *. set (M := omem Or (S (cev s))) in *.
    intros HBr HA HM. pose proof (u32_range r) as Br. pose proof HBr as HBr'. unfold arr_fits in HBr'.
    assert (Ft : arr_fits c t) by (rewrite <- Ecap; exact HB).
    assert (Frr : arr_fits c r) by (unfold arr_fits; lia).
    destruct (grown_tab_ok m A M t r c (conj Ec (conj K Hroot)) Ecap Ft Frr
                ltac:(intros x Hx; apply HA; unfold inblock; exact Hx)
                ltac:(intros x Hx; apply HM; unfold inblock; exact Hx)) as (W & TM).
    assert (HB1 : arr_fits (c + 1) r) by (unfold arr_fits; lia).
    destruct (F c TM HB1) as (T' & Fr & Hst).
    assert (Ecap' : ms_cap (cmem s') r = 2 * c).
    { unfold ms_cap.
      rewrite (word_ext (cmem s') M (u32 r + 32)) by (intros x Hx; apply Fr; unfold inarr; lia).
      rewrite (word_ext M (ms_grown A m t r) (u32 r + 32)) by (intros x Hx; apply HM; unfold inblock; lia).
      unfold ms_grown, word. rewrite word_at. rewrite Ecap.
      pose proof (twice_is c ltac:(lia) ltac:(lia)) as T2. unfold u32 in T2. exact T2. }
    split; [| split; [exact Hst | split; [exact Ecap' | split; [| exact W]]]].
    + split; [exact T' |]. rewrite Ecap'. lia.
    + intros a Ha. unfold inblock in Ha. apply Fr; unfold inarr; lia.
Qed.

End Room.

Print Assumptions mset_room.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Of a function `msets_whole` answers `true` for. *)
Theorem msets_whole_room : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    forall c, tab_room c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
    if ms_room (cmem s) (cloc s 0) then
      tab_room (c + 1) (cloc s 0) (cmem s') /\ cstk s' = [cloc s 0]
      /\ (forall a, ~ inblock (ms_cap (cmem s) (cloc s 0)) (cloc s 0) a -> cmem s' a = cmem s a)
    else
      ms_cap (cmem s) (cloc s 0) = c
      /\ (arr_fits (2 * c) (oval Or (cev s) 0%nat) ->
          (forall x, inblock c (cloc s 0) x -> omem Or (cev s) x = cmem s x) ->
          (forall x, inblock c (oval Or (cev s) 0%nat) x ->
             omem Or (S (cev s)) x = ms_grown (omem Or (cev s)) (cmem s) (cloc s 0) (oval Or (cev s) 0%nat) x) ->
          tab_room (c + 1) (oval Or (cev s) 0%nat) (cmem s') /\ cstk s' = [oval Or (cev s) 0%nat]
          /\ ms_cap (cmem s') (oval Or (cev s) 0%nat) = 2 * c
          /\ (forall a, ~ inblock (2 * c) (oval Or (cev s) 0%nat) a -> cmem s' a = omem Or (S (cev s)) a)
          /\ (forall off, 12 <= off -> off + 4 <= 36 + 16 * (c + 1) -> off + 4 <= 32 \/ 36 <= off ->
                word (omem Or (S (cev s))) (u32 (oval Or (cev s) 0%nat) + off)
                = word (cmem s) (u32 (cloc s 0) + off))).
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H uo bo tbl d Or fuel s tr o He Hs s' Hs'.
  unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E6].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_at wasm _ f E1) as (_ & rhom & T1). destruct (same_upto_at wasm _ ins E2) as (I0 & rhof & T2).
  destruct (same_upto_at wasm _ bal E3) as (B0 & rhob & T3).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  destruct (quiet_at wasm cmp E6) as (C0 & tc & T6 & Q).
  exact (mset_room uo bo (tab (module_trees wasm)) tbl ins cmp bal ra rb tc rhof rhob T2 T3 T4 T5 T6 Q I0 B0 Ra0 Rb0 C0
           rhom f al dc d Or fuel s tr o T1 He Hs s' Hs').
Qed.

Print Assumptions msets_whole_room.
