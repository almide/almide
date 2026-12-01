(* Almide trust spine — the FIRST put into a keyed table: there IS an
   execution that follows its calls, and the state it ends in.

   GuardPartInsFrame.v and GuardPartTabRoom.v speak of every execution of
   the routine that puts an entry's key: where it writes, what it keeps.
   Neither says that there is one. Here, for a table whose tree is empty
   (its root word 0) and that has room, there is: the routine's one call --
   of the insert routine, on a node of 0 -- is followed into the insert
   routine's own run, which makes no call, takes the next slot and returns.

     mset_room_run    with room, a run of the routine from an empty stack is
                      this: no call at bytes 34 and 75 and one at byte 123,
                      in the memory and with the globals it was entered
                      with, the stack as it is there; then the oracle's answer stored as the root and
                      the table returned.
     ins_leaf_exec    the insert routine on a node of 0, with any oracle,
                      from any stack, at any depth: it HAS an execution
                      (no call is made, so none is followed), ending in its
                      return with the new slot's number, the memory
                      `ins_leaf`.
     first_put_runs   so the routine that puts a key, called with room on a
                      table whose root word is 0: an execution that follows
                      the call of the insert routine is there, and it ends
                      with the table returned, the globals as they were, one
                      call counted, and the memory `ins_leaf` with the new
                      slot's number stored as the root.
     first_put_words  when the count was 0 and slots 0 and 1 lie in the
                      address space, that memory in words: root 1, count 1,
                      slot 1 holding the entry, no children and the height
                      1; no other byte written.
     fresh_first_put  of a module's function `msets_whole` answers `true`
                      for, called on the table GuardPartMNew.v's routine
                      makes with a room of one or more: the execution, the
                      words, and `tab_room 1` (GuardPartTabRoom.v) at the
                      end.

   NOT SAID: that there is an execution when the tree is not empty (then
   the insert routine calls the comparison, itself and the balancing
   routine: that such a descent ends rests on the tree's shape, of which
   nothing is proved here); that the execution is the only one (the oracle
   is chosen here: GuardPartInsFrame.v and GuardPartTabRoom.v speak of
   every execution); that the entry's key is read from a block that is
   there; what the caller does with the table returned. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame GuardPartMNew GuardPartTabRoom.
Import ListNotations.
Open Scope Z_scope.

Lemma mset_calls : forall al dc ins,
  calls (mset_tree al dc ins)
  = [(34%nat, al, 1%nat, 1%nat); (75%nat, dc, 1%nat, 0%nat); (123%nat, ins, 7%nat, 1%nat)].
Proof. reflexivity. Qed.

(* ── the words of the memory the first put ends in ── *)

Lemma first_put_words : forall m t e,
  word m (u32 t + 28) = 0 -> u32 t + 68 <= M32 ->
  let m' := mstore (ins_leaf m t e) 4 (u32 t + 24) (ins_n m t) in
  word m' (u32 t + 24) = 1 /\ word m' (u32 t + 28) = 1
  /\ word m' (u32 t + 52) = u32 e /\ word m' (u32 t + 56) = 0 /\ word m' (u32 t + 60) = 0
  /\ word m' (u32 t + 64) = 1
  /\ (forall a, ~ (u32 t + 24 <= a < u32 t + 32) -> ~ (u32 t + 52 <= a < u32 t + 68) -> m' a = m a).
Proof.
  intros m t e Hc HB m'.
  assert (En : ins_n m t = 1) by (unfold ins_n; rewrite Hc; reflexivity).
  assert (HB1 : arr_fits 1 t) by (unfold arr_fits; lia).
  assert (U1 : u32 1 = 1) by reflexivity.
  assert (Es : u32 (slot t 1) = u32 t + 16).
  { rewrite (slot_at 1 t HB1 1 ltac:(rewrite U1; lia)). rewrite U1. lia. }
  subst m'. unfold ins_leaf. cbv zeta. rewrite En, Es.
  replace (u32 t + 16 + 36) with (u32 t + 52) by lia.
  replace (u32 t + 16 + 40) with (u32 t + 56) by lia.
  replace (u32 t + 16 + 44) with (u32 t + 60) by lia.
  replace (u32 t + 16 + 48) with (u32 t + 64) by lia.
  split; [rewrite wat; reflexivity |].
  split; [rewrite !wout by lia; rewrite wat; reflexivity |].
  split; [rewrite !wout by lia; rewrite wat; reflexivity |].
  split; [rewrite !wout by lia; rewrite wat; reflexivity |].
  split; [rewrite !wout by lia; rewrite wat; reflexivity |].
  split; [rewrite !wout by lia; rewrite wat; reflexivity |].
  intros a H1 H2. rewrite !stored_out by lia. reflexivity.
Qed.

(* The table GuardPartMNew.v's routine makes, with a room of one or more:
   it has room, its root word is 0 and its count word is 0. *)
Lemma new_tab_first : forall M r cap, 1 <= u32 cap -> arr_fits (u32 cap) r ->
  ms_room (mn_mem M r cap) r = true
  /\ word (mn_mem M r cap) (u32 r + 24) = 0 /\ word (mn_mem M r cap) (u32 r + 28) = 0.
Proof.
  intros M r cap H1 HB.
  destruct (new_tab_room M r cap H1 HB) as (((Ec & K & Hroot) & _ & _) & Ecap & _).
  pose proof (word_range (mn_mem M r cap) (u32 r + 24)) as Rr.
  split; [| split; [lia | exact Ec]].
  unfold ms_room, ms_count. rewrite Ec, Ecap. apply Z.ltb_lt.
  change (u32 0) with 0. pose proof (u32_range cap) as Bc.
  assert (U : u32 (u32 cap) = u32 cap) by (unfold u32 at 1; apply Z.mod_small; exact Bc).
  rewrite U. lia.
Qed.

Section First.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* ── the routine that puts a key, with room: its run, written down ── *)

Ltac ms_norm :=
  cbv beta iota zeta delta [evals eval1 mset_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mset_post ms_tail ms_count ms_cap ms_room ms_size ms_copied ms_grown ms_key add32 sub32 mul32 shl32 word].

Ltac ms_nf c :=
  eval cbv beta iota zeta delta [evals eval1 mset_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mset_post ms_tail ms_count ms_cap ms_room ms_size ms_copied ms_grown ms_key add32 sub32 mul32 shl32 word] in c.

Lemma mset_room_run : forall O al dc ins loc mem glo ev fuel, (68 < fuel)%nat ->
  ms_room mem (loc 0) = true ->
  exists tr y s',
    run uo bo O fuel (mset_tree al dc ins) (mkC loc [] mem glo ev) = (tr, ONext s')
    /\ calls_at tr 34 = [] /\ calls_at tr 75 = [] /\ calls_at tr 123 = [y]
    /\ cstk y = [ms_key mem (loc 1) (loc 2) (loc 3) (loc 4); loc 4; loc 3; loc 2; loc 1;
                 word mem (u32 (loc 0) + 24); loc 0; loc 0]
    /\ cmem y = mem /\ cglo y = glo /\ cev y = ev
    /\ cstk s' = [loc 0] /\ cmem s' = mstore (omem O ev) 4 (u32 (loc 0) + 24) (oval O ev 0%nat)
    /\ cglo s' = oglo O ev /\ cev s' = S ev.
Proof.
  intros O al dc ins loc mem glo ev fuel Hfu Hroom.
  rewrite (evals_run uo bo O fuel (mset_tree al dc ins) _ (eq_refl : loopfree (mset_tree al dc ins) = true) Hfu).
  ms_norm.
  let c' := ms_nf (ms_room mem (loc 0)) in
  (assert (Hc : c' = true) by exact Hroom); rewrite Hc.
  change (is0 0) with true. ms_norm.
  eexists; eexists; eexists. split; [reflexivity |]. ms_norm. repeat split.
Qed.

(* ── the insert routine on a node of 0 has an execution ── *)

Lemma ins_leaf_exec : forall Or rho f cmp bal d loc st mem glo ev,
  trees f = Some (repos rho (ins_tree cmp f bal)) ->
  (forall p q, In p (poss (ins_tree cmp f bal)) -> In q (poss (ins_tree cmp f bal)) -> rho p = rho q -> p = q) ->
  u32 (loc 1) = 0 ->
  exists tr s',
    exec_r uo bo trees tbl (S d) f Or 105 (mkC loc st mem glo ev) tr (ORet s')
    /\ cstk s' = [ins_n mem (loc 0)] /\ cmem s' = ins_leaf mem (loc 0) (loc 5) /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros Or rho f cmp bal d loc st mem glo ev Hf Hinj H0.
  destruct (ins_halts uo bo Or cmp f bal (mkC loc st mem glo ev) 105%nat ltac:(lia)) as (tr0 & s' & E).
  assert (Ex : exists o, run uo bo Or 105 (ins_tree cmp f bal) (mkC loc st mem glo ev) = (tr0, o) /\ outst o s').
  { destruct E as [E | E]; eexists; (split; [exact E | reflexivity]). }
  destruct Ex as (o & Hrun & Hs').
  pose proof (ins_ends uo bo Or cmp f bal 105%nat _ tr0 o Hrun s' Hs') as P.
  cbn [cstk cloc cmem cglo cev] in P. unfold ins_post in P. cbv zeta in P.
  assert (Eq0 : (u32 (loc 1) =? 0) = true) by (apply Z.eqb_eq; exact H0).
  rewrite Eq0 in P.
  destruct P as (Ho & Hst & Hm & Hg & He & N1 & N2 & N3 & N4). subst o.
  exists (map (rl rho) tr0), s'.
  split; [| split; [exact Hst | split; [exact Hm | split; [exact Hg | exact He]]]].
  apply (exec_r_repos_back uo bo trees tbl rho (ins_tree cmp f bal) d f Or 105%nat _ tr0 (ORet s') Hf eq_refl Hinj).
  - intros q x np nr Hin. rewrite ins_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y Hin Hy. rewrite ins_calls in Hin. cbn [In] in Hin. exfalso.
    destruct Hin as [E' | [E' | [E' | [E' | []]]]]; injection E' as <- _ _ _.
    + exact (calls_at_none tr0 _ N1 y Hy).
    + exact (calls_at_none tr0 _ N2 y Hy).
    + exact (calls_at_none tr0 _ N3 y Hy).
    + exact (calls_at_none tr0 _ N4 y Hy).
Qed.

(* ── the first put ── *)

(* The oracle: the one call is answered with the insert routine's own end. *)
Definition first_orc (mem glo : Z -> Z) (t e : Z) : orc :=
  mkO (fun _ => ins_leaf mem t e) (fun _ => glo) (fun _ _ => ins_n mem t).

Theorem first_put_runs : forall rhom rhof fm f al dc cmp bal d loc mem glo ev,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  trees f = Some (repos rhof (ins_tree cmp f bal)) -> 0 <= f ->
  (forall p q, In p (poss (mset_tree al dc f)) -> In q (poss (mset_tree al dc f)) -> rhom p = rhom q -> p = q) ->
  (forall p q, In p (poss (ins_tree cmp f bal)) -> In q (poss (ins_tree cmp f bal)) -> rhof p = rhof q -> p = q) ->
  ms_room mem (loc 0) = true -> word mem (u32 (loc 0) + 24) = 0 ->
  exists Or fuel tr s',
    exec_r uo bo trees tbl (S (S d)) fm Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [loc 0]
    /\ cmem s' = mstore (ins_leaf mem (loc 0) (loc 4)) 4 (u32 (loc 0) + 24) (ins_n mem (loc 0))
    /\ cglo s' = glo /\ cev s' = S ev.
Proof.
  intros rhom rhof fm f al dc cmp bal d loc mem glo ev Hm Hf Hf0 Him Hif Hroom Hroot.
  set (Or := first_orc mem glo (loc 0) (loc 4)).
  destruct (mset_room_run Or al dc f loc mem glo ev 69%nat ltac:(lia) Hroom)
    as (tr0 & y & s' & Hrun & N34 & N75 & C123 & Ys & Ym & Yg & Ye & Sst & Sm & Sg & Sev).
  exists Or, 69%nat, (map (rl rhom) tr0), s'.
  split; [| split; [exact Sst | split; [exact Sm | split; [exact Sg | exact Sev]]]].
  apply (exec_r_repos_back uo bo trees tbl rhom (mset_tree al dc f) (S d) fm Or 69%nat _ tr0
           (ONext s') Hm eq_refl Him).
  - intros q x np nr Hin. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y' Hin Hy. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- <- <- <-;
      [exfalso; exact (calls_at_none tr0 _ N34 y' Hy) | exfalso; exact (calls_at_none tr0 _ N75 y' Hy) |].
    pose proof (in_calls_at tr0 123%nat y' Hy) as Iy. rewrite C123 in Iy. cbn [In] in Iy.
    destruct Iy as [<- | []].
    split; [rewrite Ys; cbn [length]; lia |].
    left. split; [exact Hf0 |].
    set (loc' := fun i : Z => if i =? 0 then loc 0 else if i =? 1 then word mem (u32 (loc 0) + 24)
                   else if i =? 2 then loc 1 else if i =? 3 then loc 2 else if i =? 4 then loc 3
                   else if i =? 5 then loc 4 else ms_key mem (loc 1) (loc 2) (loc 3) (loc 4)).
    assert (H1 : u32 (loc' 1) = 0).
    { change (loc' 1) with (word mem (u32 (loc 0) + 24)). rewrite Hroot. reflexivity. }
    destruct (ins_leaf_exec Or rhof f cmp bal d loc' [] mem glo ev Hf Hif H1) as (tr' & sf & He' & Fst & Fm & Fg & Fev).
    exists Or, 105%nat, (mkC loc' [] mem glo ev), tr', (ORet sf), sf.
    split; [exact He' |]. split; [| split; [reflexivity |]].
    + unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
      split; [reflexivity | split; [reflexivity |]].
      intros i Hi.
      destruct i as [| [| [| [| [| [| [| i]]]]]]]; try lia; reflexivity.
    + unfold handed_back. rewrite Ye. unfold Or, first_orc. cbn [omem oglo oval].
      split; [rewrite Fm; reflexivity |]. split; [rewrite Fg; reflexivity |].
      intros _. exists []. exact Fst.
Qed.

End First.

Print Assumptions first_put_words.
Print Assumptions first_put_runs.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Of a function `msets_whole` answers `true` for, called -- from an empty
   stack, in any memory `M` the allocator left -- on the table at `loc 0`
   that GuardPartMNew.v's routine makes of `M` with a room of one or more. *)
Theorem fresh_first_put : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) ->
  forall uo bo tbl d loc M cap glo ev,
    1 <= u32 cap -> arr_fits (u32 cap) (loc 0) ->
    exists Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel
        (mkC loc [] (mn_mem M (loc 0) cap) glo ev) tr (ONext s')
      /\ cstk s' = [loc 0] /\ cglo s' = glo /\ cev s' = S ev
      /\ tab_room 1 (loc 0) (cmem s')
      /\ word (cmem s') (u32 (loc 0) + 24) = 1
      /\ word (cmem s') (u32 (loc 0) + 52) = u32 (loc 4)
      /\ word (cmem s') (u32 (loc 0) + 56) = 0 /\ word (cmem s') (u32 (loc 0) + 60) = 0
      /\ word (cmem s') (u32 (loc 0) + 64) = 1
      /\ (forall a, ~ (u32 (loc 0) + 24 <= a < u32 (loc 0) + 32) -> ~ (u32 (loc 0) + 52 <= a < u32 (loc 0) + 68) ->
            cmem s' a = mn_mem M (loc 0) cap a).
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H uo bo tbl d loc M cap glo ev H1 HB.
  pose proof H as H'.
  unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E6].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_inj wasm _ f E1) as (_ & rhom & T1 & Him).
  destruct (same_upto_inj wasm _ ins E2) as (I0 & rhof & T2 & Hif).
  set (m := mn_mem M (loc 0) cap).
  destruct (new_tab_first M (loc 0) cap H1 HB) as (Hroom & Hroot & Hcount). fold m in Hroom, Hroot, Hcount.
  destruct (new_tab_room M (loc 0) cap H1 HB) as (TR & Ecap & _). fold m in TR, Ecap.
  destruct (first_put_runs uo bo (tab (module_trees wasm)) tbl rhom rhof f ins al dc cmp bal d loc m glo ev
              T1 T2 I0 Him Hif Hroom Hroot) as (Or & fuel & tr & s' & He & Sst & Sm & Sg & Sev).
  pose proof HB as HB'. unfold arr_fits in HB'.
  destruct (first_put_words m (loc 0) (loc 4) Hcount ltac:(lia)) as (W24 & W28 & W52 & W56 & W60 & W64 & Fr).
  cbv zeta in W24, W28, W52, W56, W60, W64, Fr. rewrite <- Sm in W24, W28, W52, W56, W60, W64, Fr.
  pose proof (msets_whole_room wasm cs f al dc ins cmp bal ra rb H' uo bo tbl (S d) Or fuel
                (mkC loc [] m glo ev) tr (ONext s') He eq_refl s' eq_refl 0 TR
                ltac:(cbn [cmem cloc]; rewrite Ecap; exact HB)) as R.
  cbn [cmem cloc] in R. rewrite Hroom in R. destruct R as (TR1 & _ & _).
  exists Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sg |]. split; [exact Sev |].
  split; [exact TR1 |]. split; [exact W24 |]. split; [exact W52 |]. split; [exact W56 |].
  split; [exact W60 |]. split; [exact W64 |]. exact Fr.
Qed.

Print Assumptions fresh_first_put.
