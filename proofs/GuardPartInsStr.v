(* Almide trust spine — "an insert routine WHOSE COMPARISON IS THE STRINGS'
   ORDER", as one list the kernel computes.

   GuardPartInsState.v, GuardPartInsRuns.v, GuardPartPutRuns.v and
   GuardPartPutSame.v speak of a module's insert routine (and put) under two
   premises: `inss_whole` (`msets_whole`) answers `true` for the routine, and
   `cmps_all` answers `true` for the function it calls as its comparison.
   Each is the kernel's answer; that they are answers about the SAME function
   number was, until this file, put together by the script that counts
   (scripts/probe-yardstick/yard_sum.py). Here it is one list:

     inss_string wasm cs    per candidate (the routine, its comparison, the
                            balancing routine, the two rotations): `true`
                            when `inss_whole` answers `true` for the candidate
                            AND `cmps_all` answers `true` for that
                            candidate's comparison.
     msets_string wasm cs   the same of the put's candidates.

   and a row `true` in it gives both premises (`inss_string_both`,
   `msets_string_both`), so the theorems are restated from one row:
   `inss_str_state`, `inss_str_runs`, `msets_str_state`,
   `msets_str_room_runs`, `msets_str_same_room`.

   Nothing new is proved of the routines here. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns GuardPartInsState
  GuardPartPutSame.
Import ListNotations.
Open Scope Z_scope.

(* The answer of a list asked of one candidate. *)
Definition one_b {A : Type} (l : list (A * bool)) : bool :=
  match l with
  | [(_, b)] => b
  | _ => false
  end.

Lemma one_b_in : forall (A : Type) (l : list (A * bool)) (x : A),
  (exists b, l = [(x, b)]) -> one_b l = true -> In (x, true) l.
Proof. intros A l x [b ->] H. cbn [one_b] in H. subst b. left. reflexivity. Qed.

Definition inss_string (wasm : list Z) (cs : list icand) : list (icand * bool) :=
  map (fun c => match c with
                | (f, cmp, bal, ra, rb) => (c, one_b (inss_whole wasm [c]) && one_b (cmps_all wasm [cmp]))
                end) cs.

Definition msets_string (wasm : list Z) (cs : list mcand) : list (mcand * bool) :=
  map (fun c => match c with
                | (f, al, dc, ins, cmp, bal, ra, rb) =>
                    (c, one_b (msets_whole wasm [c]) && one_b (cmps_all wasm [cmp]))
                end) cs.

Lemma inss_string_both : forall wasm cs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_string wasm cs) ->
  In ((f, cmp, bal, ra, rb), true) (inss_whole wasm [(f, cmp, bal, ra, rb)]) /\ In (cmp, true) (cmps_all wasm [cmp]).
Proof.
  intros wasm cs f cmp bal ra rb H. unfold inss_string in H.
  apply in_map_iff in H. destruct H as ([[[[f' cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  split; (apply one_b_in; [eexists; reflexivity | assumption]).
Qed.

Lemma msets_string_both : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_string wasm cs) ->
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm [(f, al, dc, ins, cmp, bal, ra, rb)])
  /\ In (cmp, true) (cmps_all wasm [cmp]).
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H. unfold msets_string in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  split; (apply one_b_in; [eexists; reflexivity | assumption]).
Qed.

(* ── the theorems, from one row ── *)

Theorem inss_str_state : forall wasm cs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_string wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel s tr o ->
    forall s', outst o s' ->
    exists m' r rest,
      ins_fun d (cmem s) (cloc s 0) (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4) (cloc s 5) (cloc s 6) = Some (m', r)
      /\ cmem s' = m' /\ cstk s' = r :: rest /\ cglo s' = cglo s.
Proof.
  intros wasm cs f cmp bal ra rb H. destruct (inss_string_both wasm cs f cmp bal ra rb H) as [A B].
  exact (inss_string_state wasm [(f, cmp, bal, ra, rb)] [cmp] f cmp bal ra rb A B).
Qed.

Theorem inss_str_runs : forall wasm cs f cmp bal ra rb,
  In ((f, cmp, bal, ra, rb), true) (inss_string wasm cs) ->
  forall uo bo tbl t mem c (rk : Z -> nat),
    arr_fits c t -> kids_ok c t mem ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    forall loc st glo ev, loc 0 = t -> u32 (loc 1) <= c ->
    exists d Or fuel tr o s',
      exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel (mkC loc st mem glo ev) tr o
      /\ outst o s' /\ cglo s' = glo /\ exists v rest, cstk s' = v :: rest.
Proof.
  intros wasm cs f cmp bal ra rb H. destruct (inss_string_both wasm cs f cmp bal ra rb H) as [A B].
  exact (inss_string_runs wasm [(f, cmp, bal, ra, rb)] [cmp] f cmp bal ra rb A B).
Qed.

Theorem msets_str_state : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_string wasm cs) ->
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let T := if ms_room (cmem s) (cloc s 0) then cloc s 0 else oval Or (cev s) 0%nat in
    let M := if ms_room (cmem s) (cloc s 0) then cmem s else omem Or (S (cev s)) in
    exists m2 r2,
      ins_fun d M T (word M (u32 T + 24)) (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)
              (ms_key M (cloc s 1) (cloc s 2) (cloc s 3) (cloc s 4)) = Some (m2, r2)
      /\ cmem s' = mstore m2 4 (u32 T + 24) r2 /\ cstk s' = [T].
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H.
  destruct (msets_string_both wasm cs f al dc ins cmp bal ra rb H) as [A B].
  exact (msets_string_state wasm [(f, al, dc, ins, cmp, bal, ra, rb)] [cmp] f al dc ins cmp bal ra rb A B).
Qed.

Theorem msets_str_room_runs : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_string wasm cs) ->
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
  intros wasm cs f al dc ins cmp bal ra rb H.
  destruct (msets_string_both wasm cs f al dc ins cmp bal ra rb H) as [A B].
  exact (msets_string_room_runs wasm [(f, al, dc, ins, cmp, bal, ra, rb)] [cmp] f al dc ins cmp bal ra rb A B).
Qed.

Theorem msets_str_same_room : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_string wasm cs) ->
  forall uo bo tbl s d1 Or1 fuel1 tr1 o1 s1 d2 Or2 fuel2 tr2 o2 s2,
    cstk s = [] -> ms_room (cmem s) (cloc s 0) = true ->
    exec_r uo bo (tab (module_trees wasm)) tbl (S d1) f Or1 fuel1 s tr1 o1 -> outst o1 s1 ->
    exec_r uo bo (tab (module_trees wasm)) tbl (S d2) f Or2 fuel2 s tr2 o2 -> outst o2 s2 ->
    cmem s1 = cmem s2 /\ cstk s1 = cstk s2.
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H.
  destruct (msets_string_both wasm cs f al dc ins cmp bal ra rb H) as [A B].
  exact (msets_string_same_room wasm [(f, al, dc, ins, cmp, bal, ra, rb)] [cmp] f al dc ins cmp bal ra rb A B).
Qed.

Print Assumptions inss_str_state.
Print Assumptions msets_str_state.
