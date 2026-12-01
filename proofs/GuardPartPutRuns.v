(* Almide trust spine — the put into a keyed table that has room HAS an
   execution that follows its call of the insert routine, when the tree has
   no cycle; and that execution ends as GuardPartTabRoom.v says every one
   does.

   GuardPartFirstPut.v says so of a table whose tree is empty. Here the
   tree is any: GuardPartInsRuns.v's execution of the insert routine, from
   the table's root, is what the put's one call is followed into.

     put_room_runs    the routine that puts an entry's key, from an empty
                      stack, on a table that has room, whose root word and
                      child words (slots 0 to the count) hold numbers no
                      greater than the count, whose slots lie in the address
                      space and whose child words lead round in no cycle (a
                      number for every slot, smaller at each child), the
                      comparison a tree with the run GuardPartInsRuns.v
                      asks: there IS an execution that follows the call of
                      the insert routine, and it ends with the table
                      returned, the globals as they were, one call counted.
     msets_string_room_runs
                      of a module's functions -- `msets_whole` answers
                      `true` for the put and `cmps_all` for the comparison
                      (the strings' order): under `tab_room` (the count no
                      more than the room, the room one or more), the table's
                      block in the address space, room for one more and no
                      cycle, the execution is there, and at its end
                      `tab_room` holds with the count one more and no byte
                      outside the table's block is written.

   NOT SAID: the put into a FULL table (the allocator's call and the call
   that gives the old table up are not followed: the allocator has no
   theorem on the reference run); that the premise of no cycle holds again
   after -- it does NOT always: a table may meet every premise here -- no cycle among them -- and the put leave one with a cycle: when a
   node is the child of two nodes and a height word is stale, a rotation makes one. What would keep the
   premise is that the nodes are a TREE (no node the child of two) and that every height word is one more
   than the taller child's; neither is proved; that
   the execution is the only one; a comparison other than the strings'
   order at the level of a module. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns.
Import ListNotations.
Open Scope Z_scope.

Section Put.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable fm al dc f cmp bal ra rb : Z.
Variable tc : list node.
Variable rhom rhof rhob : nat -> nat.
Hypothesis Hm : trees fm = Some (repos rhom (mset_tree al dc f)).
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some tc.
Hypothesis Hcc : calls tc = [].
Hypothesis Hcr : forall O loc m glo ev, exists F tr o s' v rest,
  run uo bo O F tc (mkC loc [] m glo ev) = (tr, o) /\ outst o s' /\ cmem s' = m /\ cglo s' = glo
  /\ cstk s' = v :: rest.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.
Hypothesis Him : forall p q, In p (poss (mset_tree al dc f)) -> In q (poss (mset_tree al dc f)) ->
  rhom p = rhom q -> p = q.
Hypothesis Hif : forall p q, In p (poss (ins_tree cmp f bal)) -> In q (poss (ins_tree cmp f bal)) ->
  rhof p = rhof q -> p = q.
Hypothesis Hib : forall p q, In p (poss (bal_tree ra rb)) -> In q (poss (bal_tree ra rb)) ->
  rhob p = rhob q -> p = q.

Theorem put_room_runs : forall t mem c (rk : Z -> nat) loc glo ev,
  arr_fits c t -> kids_ok c t mem -> word mem (u32 t + 24) <= c ->
  (forall i, 1 <= i <= c ->
     (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
  loc 0 = t -> ms_room mem t = true ->
  exists d Or fuel tr s',
    exec_r uo bo trees tbl d fm Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [t] /\ cglo s' = glo /\ cev s' = S ev.
Proof using Hm Hf Hb Hra Hrb Hc Hcc Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Him Hif Hib.
  intros t mem c rk loc glo ev HB HK Hroot Hrk Ht Hroom.
  rewrite <- Ht in Hroom.
  (* the insert routine's execution, from the root *)
  set (root := word mem (u32 t + 24)).
  set (loc' := fun i : Z => if i =? 0 then t else if i =? 1 then root
                 else if i =? 2 then loc 1 else if i =? 3 then loc 2 else if i =? 4 then loc 3
                 else if i =? 5 then loc 4 else ms_key mem (loc 1) (loc 2) (loc 3) (loc 4)).
  assert (Ur : u32 (loc' 1) = root) by (change (loc' 1) with root; apply word_u32).
  set (n := S (rk root)).
  destruct (ins_runs_at uo bo trees tbl f cmp bal ra rb tc rhof rhob Hf Hb Hra Hrb Hc Hcc Hcr Hf0 Hb0 Hra0 Hrb0 Hc0
              Hif Hib t mem c rk HB HK Hrk n loc' [] glo ev eq_refl
              ltac:(rewrite Ur; exact Hroot) ltac:(rewrite Ur; unfold n; lia))
    as (O2 & F2 & tr2 & o2 & s2 & E2 & Out2 & G2 & r2 & rest2 & St2).
  (* the put's own run, the one call answered with that execution's end *)
  set (Or := mkO (fun _ => cmem s2) (fun _ => glo) (fun _ _ => r2)).
  destruct (mset_room_run uo bo Or al dc f loc mem glo ev 69%nat ltac:(lia) Hroom)
    as (tr0 & y & s' & Hrun & N34 & N75 & C123 & Ys & Ym & Yg & Ye & Sst & Sm & Sg & Sev).
  rewrite Ht in Ys, Sst.
  exists (S (S (S n))), Or, 69%nat, (map (rl rhom) tr0), s'.
  split; [| split; [exact Sst | split; [exact Sg | exact Sev]]].
  apply (exec_r_repos_back uo bo trees tbl rhom (mset_tree al dc f) (S (S n)) fm Or 69%nat _ tr0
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
    exists O2, F2, (mkC loc' [] mem glo ev), tr2, o2, s2.
    split; [exact E2 |]. split; [| split; [exact Out2 |]].
    + unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
      split; [reflexivity | split; [reflexivity |]].
      intros i Hi.
      destruct i as [| [| [| [| [| [| [| i]]]]]]]; try lia; reflexivity.
    + unfold handed_back. rewrite Ye. unfold Or. cbn [omem oglo oval].
      split; [reflexivity |]. split; [symmetry; exact G2 |].
      intros _. exists rest2. exact St2.
Qed.

End Put.

Print Assumptions put_room_runs.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Of a put `msets_whole` answers `true` for whose comparison `cmps_all`
   answers `true` for, called from an empty stack on a table with room. *)
Theorem msets_string_room_runs : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl mem c (rk : Z -> nat) loc glo ev,
    tab_room c (loc 0) mem -> arr_fits (ms_cap mem (loc 0)) (loc 0) -> ms_room mem (loc 0) = true ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 (loc 0%Z) + 16 * i + 40)) < rk i)%nat
       /\ (rk (word mem (u32 (loc 0%Z) + 16 * i + 44)) < rk i)%nat) ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [loc 0] /\ cglo s' = glo /\ cev s' = S ev
      /\ tab_room (c + 1) (loc 0) (cmem s')
      /\ (forall a, ~ inblock (ms_cap mem (loc 0)) (loc 0) a -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl mem c rk loc glo ev TR HBc Hroom Hrk.
  pose proof H as H'.
  unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_inj wasm _ f E1) as (_ & rhom & T1 & Him).
  destruct (same_upto_inj wasm _ ins E2) as (I0 & rhof & T2 & Hif).
  destruct (same_upto_inj wasm _ bal E3) as (B0 & rhob & T3 & Hib).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  unfold cmps_all in Hcm. cbv zeta in Hcm.
  apply in_map_iff in Hcm. destruct Hcm as (c' & Ec & _). injection Ec as -> Ec.
  destruct (tab_at wasm cmp _ Ec) as [C0 T6].
  pose proof TR as TR'. destruct TR' as ((Ecount & HK & Hroot) & Hle & H1).
  pose proof HBc as HB'. unfold arr_fits in HB'.
  assert (HB : arr_fits c (loc 0)) by (unfold arr_fits; lia).
  destruct (put_room_runs uo bo (tab (module_trees wasm)) tbl f al dc ins cmp bal ra rb cmp_tree rhom rhof rhob
              T1 T2 T3 T4 T5 T6 eq_refl (cmp_tree_runs uo bo) I0 B0 Ra0 Rb0 C0 Him Hif Hib
              (loc 0) mem c rk loc glo ev HB HK Hroot Hrk eq_refl Hroom)
    as (d & Or & fuel & tr & s' & He & Sst & Sg & Sev).
  destruct d as [| d]; [destruct He |].
  pose proof (msets_whole_room wasm cs f al dc ins cmp bal ra rb H' uo bo tbl d Or fuel
                (mkC loc [] mem glo ev) tr (ONext s') He eq_refl s' eq_refl c TR HBc) as R.
  cbn [cmem cloc] in R. rewrite Hroom in R. destruct R as (TR1 & _ & Fr).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sg |]. split; [exact Sev |].
  split; [exact TR1 | exact Fr].
Qed.

Print Assumptions msets_string_room_runs.
