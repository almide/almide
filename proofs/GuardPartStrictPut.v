(* Almide trust spine — a put on a table with room: THE MODULE'S OWN
   EXECUTION is there, and ends in the table's invariant.

   GuardPartPutRuns.v exhibits an execution of the put that follows its call
   of the insert routine; GuardPartTreeInv.v says it ends in `tab_inv` of
   one more. Here the execution exhibited enters every function in its
   FRAME (GuardPartStrictIns.v, GuardPartStrictBal.v), so it is an `exec_s`
   and, by GuardPartModBack.v, the module's own:

     put_room_strict     the put, from an empty stack on a table with room
                         whose child words come to no cycle, has an
                         `exec_s`.
     msets_string_room_strict
                         of a put the kernel's lists answer `true` for.
     module_put_room_runs
                         so on a `tab_inv c` with room: with fuel enough,
                         `mfun` (the module's own execution) ends, the
                         table returned, in `tab_inv (c + 1)` at the same
                         address. (That no byte outside the table's block
                         changes is not in this statement: it is
                         GuardPartTreeInv.v's `msets_string_room_inv` and
                         GuardPartHeapPut.v's `module_put_room_heap`.)

   NOT SAID: the put that grows the table; order and balance of the tree. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv
  GuardPartModExec GuardPartModBack GuardPartStrictBal GuardPartStrictIns.
Import ListNotations.
Open Scope Z_scope.

Section Put.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable Env : list nat -> orc.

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
Hypothesis Hco : oposs tc = [].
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

Theorem put_room_strict : forall t mem c (rk : Z -> nat) path loc glo ev,
  arr_fits c t -> kids_ok c t mem -> word mem (u32 t + 24) <= c ->
  (forall i, 1 <= i <= c ->
     (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
  loc 0 = t -> ms_room mem t = true ->
  exists d Or fuel tr s',
    exec_s uo bo trees Env d path fm Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [t] /\ cglo s' = glo /\ cev s' = S ev.
Proof using tbl Hm Hf Hb Hra Hrb Hc Hcc Hco Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Him Hif Hib.
  intros t mem c rk path loc glo ev HB HK Hroot Hrk Ht Hroom.
  rewrite <- Ht in Hroom.
  (* the insert routine's execution, from the root *)
  set (root := word mem (u32 t + 24)).
  set (loc' := floc 7 [ms_key mem (loc 1) (loc 2) (loc 3) (loc 4); loc 4; loc 3; loc 2; loc 1; root; t; t]).
  assert (Ur : u32 (loc' 1) = root) by (change (loc' 1) with root; apply word_u32).
  set (n := S (rk root)).
  destruct (ins_strict_at uo bo trees tbl Env f cmp bal ra rb tc rhof rhob Hf Hb Hra Hrb Hc Hcc Hco Hcr
              Hf0 Hb0 Hra0 Hrb0 Hc0 Hif Hib t mem c rk HB HK Hrk n (ev :: path) loc' [] glo 0%nat eq_refl
              ltac:(rewrite Ur; exact Hroot) ltac:(rewrite Ur; unfold n; lia))
    as (O2 & F2 & tr2 & o2 & s2 & E2 & Out2 & G2 & r2 & rest2 & St2).
  (* the put's own run, the one call answered with that execution's end *)
  set (Or := mkO (fun _ => cmem s2) (fun _ => glo) (fun _ _ => r2)).
  destruct (mset_room_run uo bo Or al dc f loc mem glo ev 69%nat ltac:(lia) Hroom)
    as (tr0 & y & s' & Hrun & N34 & N75 & C123 & Ys & Ym & Yg & Ye & Sst & Sm & Sg & Sev).
  rewrite Ht in Ys, Sst.
  exists (S (S (S n))), Or, 69%nat, (map (rl rhom) tr0), s'.
  split; [| split; [exact Sst | split; [exact Sg | exact Sev]]].
  apply (exec_s_back uo bo trees Env rhom (mset_tree al dc f) (S (S n)) path fm Or 69%nat _ tr0
           (ONext s') Hm eq_refl eq_refl Him).
  - intros q x np nr Hin. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y' Hin Hy. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- <- <- <-;
      [exfalso; exact (calls_at_none tr0 _ N34 y' Hy) | exfalso; exact (calls_at_none tr0 _ N75 y' Hy) |].
    pose proof (in_calls_at tr0 123%nat y' Hy) as Iy. rewrite C123 in Iy. cbn [In] in Iy.
    destruct Iy as [<- | []].
    split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hf0 |].
    exists O2, F2, tr2, o2, s2.
    split; [unfold frame; rewrite Ys, Ym, Yg, Ye; exact E2 |].
    split; [exact Out2 |]. split; [rewrite St2; cbn [length]; lia |].
    rewrite Ye. unfold Or. cbn [omem oglo oval].
    split; [reflexivity |]. split; [symmetry; exact G2 |]. intros _. rewrite St2. reflexivity.
Qed.

End Put.

Print Assumptions put_room_strict.

Theorem msets_string_room_strict : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo Env path mem c (rk : Z -> nat) loc glo ev,
    tab_room c (loc 0) mem -> arr_fits (ms_cap mem (loc 0)) (loc 0) -> ms_room mem (loc 0) = true ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 (loc 0%Z) + 16 * i + 40)) < rk i)%nat
       /\ (rk (word mem (u32 (loc 0%Z) + 16 * i + 44)) < rk i)%nat) ->
    exists d Or fuel tr s',
      exec_s uo bo (tab (module_trees wasm)) Env d path f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [loc 0] /\ cglo s' = glo /\ cev s' = S ev.
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo Env path mem c rk loc glo ev TR HBc Hroom Hrk.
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
  exact (put_room_strict uo bo (tab (module_trees wasm)) [] Env f al dc ins cmp bal ra rb cmp_tree rhom rhof rhob
           T1 T2 T3 T4 T5 T6 eq_refl eq_refl (cmp_tree_runs uo bo) I0 B0 Ra0 Rb0 C0 Him Hif Hib
           (loc 0) mem c rk path loc glo ev HB HK Hroot Hrk eq_refl Hroom).
Qed.

Theorem module_put_room_runs : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl Env Tgt path mem c loc glo ev,
    tab_inv c (loc 0) mem -> ms_room mem (loc 0) = true ->
    exists d tr s' F,
      (forall fuel, (F <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [loc 0] /\ cglo s' = glo
      /\ tab_inv (c + 1) (loc 0) (cmem s').
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl Env Tgt path mem c loc glo ev (HT & Hle & H1 & HB) Hr.
  pose proof HT as HT0. destruct HT0 as (_ & _ & _ & _ & _ & _ & Cn).
  destruct (room_count c _ _ Cn Hr) as [Hc0 Hc1].
  destruct (tree_tab_ok _ _ HB c mem ltac:(lia) HT) as [Tok Rk].
  assert (TR : tab_room c (loc 0) mem) by (split; [exact Tok | lia]).
  destruct (msets_string_room_strict wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo Env path mem c
              (fun j => Z.to_nat (fld mem (loc 0) j 48)) loc glo ev TR HB Hr Rk)
    as (d & Or & fuel & tr & s' & He & Es & Eg & _).
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  destruct d as [| d]; [destruct Her |].
  destruct (msets_string_room_keeps wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d Or fuel _ tr _ Her
              eq_refl s' eq_refl c HT HB Hr) as (T1 & K1 & _).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) path f Or fuel _ tr _ s' He eq_refl)
    as (F & HF).
  exists (S d), tr, s', F. split; [exact HF |]. split; [exact Es |]. split; [exact Eg |].
  split; [exact T1 |]. cbn [cmem cloc] in K1. rewrite K1. split; [exact Hc1 | split; [exact H1 | exact HB]].
Qed.

Print Assumptions msets_string_room_strict.
Print Assumptions module_put_room_runs.
