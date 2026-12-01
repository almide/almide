(* Almide trust spine — a put into a keyed table that has room ends in ONE
   state: two executions that follow the call of the insert routine, from the
   same state, end the same.

   GuardPartInsState.v's `mset_state` writes the memory a put ends in as a
   function of the table and memory it goes on with. With room those are the
   table and the memory it was entered with, so the end is a function of the
   state entered -- whatever the oracle, the fuel and the depth.

     mset_same_room   two executions of the routine that puts an entry's
                      key, each following its call of the insert routine,
                      from the same state with an empty stack and room in
                      the table: the same memory at the end, the same stack
                      (the table).
     msets_string_same_room
                      of a module's function `msets_whole` answers `true`
                      for whose comparison `cmps_all` answers `true` for.

   With GuardPartPutRuns.v (there is such an execution when there is room
   and the tree has no cycle) the put with room has exactly one end.

   NOT SAID: the same of a put into a full table (there the end is a
   function of the block the allocator answered and of the memory the call
   that gives the old table up left, and two executions may be handed
   different ones); anything GuardPartInsState.v does not say. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartInsState.
Import ListNotations.
Open Scope Z_scope.

Section Same.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable f cmp bal ra rb : Z.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some cmp_tree.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.

Theorem mset_same_room : forall rhom fm al dc s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2,
  trees fm = Some (repos rhom (mset_tree al dc f)) -> cstk s = [] -> ms_room (cmem s) (cloc s 0) = true ->
  exec_r uo bo trees tbl (S d1) fm Or1 fuel1 s tr1 o1 -> outst o1 s1 ->
  exec_r uo bo trees tbl (S d2) fm Or2 fuel2 s tr2 o2 -> outst o2 s2 ->
  cmem s1 = cmem s2 /\ cstk s1 = cstk s2.
Proof using Hf Hb Hra Hrb Hc Hf0 Hb0 Hra0 Hrb0 Hc0.
  intros rhom fm al dc s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2 Hm Hs Hroom E1 H1 E2 H2.
  pose proof (mset_state uo bo trees tbl f cmp bal ra rb rhof rhob Hf Hb Hra Hrb Hc Hf0 Hb0 Hra0 Hrb0 Hc0
                rhom fm al dc d1 Or1 fuel1 s tr1 o1 Hm E1 Hs s1 H1) as P1.
  pose proof (mset_state uo bo trees tbl f cmp bal ra rb rhof rhob Hf Hb Hra Hrb Hc Hf0 Hb0 Hra0 Hrb0 Hc0
                rhom fm al dc d2 Or2 fuel2 s tr2 o2 Hm E2 Hs s2 H2) as P2.
  cbv zeta in P1, P2. rewrite Hroom in P1, P2.
  destruct P1 as (m1 & r1 & F1 & M1 & S1). destruct P2 as (m2 & r2 & F2 & M2 & S2).
  pose proof (ins_fun_more d2 d1 _ _ _ _ _ _ _ _ _ F1) as F1'.
  pose proof (ins_fun_more d1 d2 _ _ _ _ _ _ _ _ _ F2) as F2'.
  rewrite (Nat.add_comm d2 d1) in F1'. rewrite F1' in F2'. injection F2' as Em Er.
  split; [rewrite M1, M2, Em, Er; reflexivity | rewrite S1, S2; reflexivity].
Qed.

End Same.

Print Assumptions mset_same_room.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Theorem msets_string_same_room : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2,
    cstk s = [] -> ms_room (cmem s) (cloc s 0) = true ->
    exec_r uo bo (tab (module_trees wasm)) tbl (S d1) f Or1 fuel1 s tr1 o1 -> outst o1 s1 ->
    exec_r uo bo (tab (module_trees wasm)) tbl (S d2) f Or2 fuel2 s tr2 o2 -> outst o2 s2 ->
    cmem s1 = cmem s2 /\ cstk s1 = cstk s2.
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2
         Hs Hroom E1 H1 E2 H2.
  unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1' E2'].
  destruct (same_upto_at wasm _ f E1') as (_ & rhom & T1). destruct (same_upto_at wasm _ ins E2') as (I0 & rhof & T2).
  destruct (same_upto_at wasm _ bal E3) as (B0 & rhob & T3).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  unfold cmps_all in Hcm. cbv zeta in Hcm.
  apply in_map_iff in Hcm. destruct Hcm as (c' & Ec & _). injection Ec as -> Ec.
  destruct (tab_at wasm cmp _ Ec) as [C0 T6].
  exact (mset_same_room uo bo (tab (module_trees wasm)) tbl ins cmp bal ra rb rhof rhob T2 T3 T4 T5 T6 I0 B0 Ra0 Rb0 C0
           rhom f al dc s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2 T1 Hs Hroom E1 H1 E2 H2).
Qed.

Print Assumptions msets_string_same_room.
