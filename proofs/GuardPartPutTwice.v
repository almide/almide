(* Almide trust spine — two puts into a keyed table just made: both have an
   execution that follows its calls.

   GuardPartInsRuns.v and GuardPartPutRuns.v say an execution is there under
   a premise: the table's child words lead round in no cycle. That premise
   is not empty. The table GuardPartMNew.v's routine makes has no node; the
   table the first put leaves (GuardPartFirstPut.v) has one, with no
   children -- and of a table with one node whose two child words are 0 the
   premise holds, with the number 1 for slot 1 and 0 for every other.

     one_node_rank    that: the premise of GuardPartInsRuns.v for a count of
                      one, from the two child words of slot 1 being 0.
     second_put_runs  so a put into a table with one node without children,
                      `tab_room 1` and a room of two or more has an
                      execution, ending with `tab_room 2` and no byte
                      outside the table's block written (the comparison the
                      strings' order).
     fresh_two_puts   and of the table the empty-tree routine makes with a
                      room of two or more: the first put has an execution,
                      and from the memory it ends in a second put -- with
                      any operands on the same table -- has one, ending with
                      `tab_room 2`.

   NOT SAID: a third put (after the second the tree has two nodes, one the
   other's child: the premise holds of it, but that is not proved here, and
   from the third on a rotation may move child words -- that no cycle comes
   of it rests on the nodes being a tree and the height words being those of
   the tree, neither of which is proved); anything of a table that is full. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns.
Import ListNotations.
Open Scope Z_scope.

(* The number of a slot, for a tree of one node: 1 for slot 1, 0 for the rest. *)
Definition rk1 (j : Z) : nat := if j =? 1 then 1%nat else 0%nat.

Lemma one_node_rank : forall mem t,
  word mem (u32 t + 56) = 0 -> word mem (u32 t + 60) = 0 ->
  forall i, 1 <= i <= 1 ->
    (rk1 (word mem (u32 t + 16 * i + 40)) < rk1 i)%nat /\ (rk1 (word mem (u32 t + 16 * i + 44)) < rk1 i)%nat.
Proof.
  intros mem t H56 H60 i Hi. assert (E : i = 1) by lia. subst i.
  replace (u32 t + 16 * 1 + 40) with (u32 t + 56) by lia.
  replace (u32 t + 16 * 1 + 44) with (u32 t + 60) by lia.
  rewrite H56, H60. change (rk1 0) with 0%nat. change (rk1 1) with 1%nat. lia.
Qed.

Theorem second_put_runs : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl mem loc glo ev,
    tab_room 1 (loc 0) mem -> arr_fits (ms_cap mem (loc 0)) (loc 0) -> 2 <= ms_cap mem (loc 0) ->
    word mem (u32 (loc 0) + 56) = 0 -> word mem (u32 (loc 0) + 60) = 0 ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [loc 0] /\ cglo s' = glo /\ cev s' = S ev
      /\ tab_room 2 (loc 0) (cmem s')
      /\ (forall a, ~ inblock (ms_cap mem (loc 0)) (loc 0) a -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl mem loc glo ev TR HB H2 W56 W60.
  assert (Hroom : ms_room mem (loc 0) = true).
  { destruct TR as ((Ec & _ & _) & _ & _). unfold ms_room, ms_count. rewrite Ec.
    apply Z.ltb_lt. change (u32 1) with 1.
    pose proof (word_range mem (u32 (loc 0) + 32)) as Rc. fold (ms_cap mem (loc 0)) in Rc.
    assert (U : u32 (ms_cap mem (loc 0)) = ms_cap mem (loc 0)) by (unfold u32; apply Z.mod_small; exact Rc).
    rewrite U. lia. }
  exact (msets_string_room_runs wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl mem 1 rk1 loc glo ev
           TR HB Hroom (one_node_rank mem (loc 0) W56 W60)).
Qed.

Theorem fresh_two_puts : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl d loc M cap glo ev,
    2 <= u32 cap -> arr_fits (u32 cap) (loc 0) ->
    exists Or fuel tr s1,
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel
        (mkC loc [] (mn_mem M (loc 0) cap) glo ev) tr (ONext s1)
      /\ cstk s1 = [loc 0] /\ tab_room 1 (loc 0) (cmem s1)
      /\ forall loc2 glo2 ev2, loc2 0 = loc 0 ->
           exists d2 Or2 fuel2 tr2 s2,
             exec_r uo bo (tab (module_trees wasm)) tbl (S d2) f Or2 fuel2 (mkC loc2 [] (cmem s1) glo2 ev2) tr2
               (ONext s2)
             /\ cstk s2 = [loc 0] /\ tab_room 2 (loc 0) (cmem s2).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl d loc M cap glo ev H2 HB.
  destruct (fresh_first_put wasm cs f al dc ins cmp bal ra rb H uo bo tbl d loc M cap glo ev ltac:(lia) HB)
    as (Or & fuel & tr & s1 & He & Sst & _ & _ & TR1 & _ & _ & W56 & W60 & _ & Fr).
  exists Or, fuel, tr, s1. split; [exact He |]. split; [exact Sst |]. split; [exact TR1 |].
  intros loc2 glo2 ev2 E2.
  destruct (new_tab_room M (loc 0) cap ltac:(lia) HB) as (_ & Ecap & _).
  assert (Ec1 : ms_cap (cmem s1) (loc 0) = u32 cap).
  { rewrite <- Ecap. unfold ms_cap. apply word_ext. intros x Hx. apply Fr; lia. }
  destruct (second_put_runs wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl (cmem s1) loc2 glo2 ev2
              ltac:(rewrite E2; exact TR1) ltac:(rewrite E2, Ec1; exact HB) ltac:(rewrite E2, Ec1; exact H2)
              ltac:(rewrite E2; exact W56) ltac:(rewrite E2; exact W60))
    as (d2 & Or2 & fuel2 & tr2 & s2 & He2 & Sst2 & _ & _ & TR2 & _).
  exists d2, Or2, fuel2, tr2, s2. split; [exact He2 |]. rewrite E2 in Sst2, TR2. split; [exact Sst2 | exact TR2].
Qed.

Print Assumptions second_put_runs.
Print Assumptions fresh_two_puts.
