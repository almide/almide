(* Almide trust spine — the list routines that grow a list, entered in
   frames: THE MODULE'S OWN EXECUTION of each is there.

   GuardPartGrowRuns.v exhibits, of the routine that appends eight bytes to
   a full list and of the routine that makes room in a short one, an
   execution that follows its calls (the allocator, the copying routine,
   the routine that gives the old list up -- and through it the free
   routine). Here every function is entered in its FRAME (its operands,
   zeros, an empty stack), so each execution is an `exec_s`
   (GuardPartModBack.v): the kind that is the module's own.

     dec_exec_s          the routine that gives a list up.
     push8_full_strict, resv_short_strict
                         the two routines, the allocator's run from its
                         frame a quiet one under the environment's table of
                         answers.
     push8s_heap_strict, resvs_heap_strict
                         of functions the kernel's lists answer `true` for.
     module_push8_runs, module_resv_runs
                         so: with fuel enough, `mfun` (the module's own
                         execution) ends with the new list returned, the old
                         list's bytes in it (and, appending, the eight
                         bytes after them), its length word set, and no
                         byte changed outside the new block, the old
                         list's count word and first payload word, and the
                         allocator's list heads.

   The old list may be a STATIC one: the premise on it is that its count
   word is not zero OR that it lies under the floor the releasing routine
   tests when the allocator has answered (`under_then`: that routine then
   touches nothing) -- and, for the routine that keeps room, that its count
   is not more than one OR that it lies under that routine's own floor.

   NOT SAID: more than GuardPartGrowRuns.v says of the routines; the
   allocator's premises (the heap's own invariant is not shown). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartPutFullRuns GuardPartGrowRuns GuardPartDecEnd GuardPartModExec GuardPartModBack GuardPartStrictNew
  GuardPartStrictBal GuardPartStrictFull.
Import ListNotations.
Open Scope Z_scope.

(* Whatever state the allocator's run from its frame ends in, the block `l`
   is under the floor its globals then hold in the global `g`: the test the
   releasing routine makes before it touches a block. *)
Definition under_then (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (ta : list node) (O1 : orc)
  (mem glo : Z -> Z) (n g l : Z) : Prop :=
  forall fuel tra oa sa, run uo bo O1 fuel ta (mkC (floc 1 [n]) [] mem glo 0%nat) = (tra, oa) -> outst oa sa ->
    rv_below (cglo sa) g l = true.

Section Dec.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable Env : list nat -> orc.

Variable dc g ex fr : Z.
Variable rho : nat -> nat.
Hypothesis Hdc : trees dc = Some (repos rho (dec_tree g ex fr)).
Hypothesis Hid : forall p q, In p (poss (dec_tree g ex fr)) -> In q (poss (dec_tree g ex fr)) -> rho p = rho q -> p = q.
Hypothesis Hfr : trees fr = Some free_tree.
Hypothesis Hfr0 : 0 <= fr.
Hypothesis Hclz : clz_means uo.

Theorem dec_exec_s : forall d path loc mem glo ev,
  rv_below glo g (loc 0) = true \/ dc_none mem (loc 0) = false ->
  word mem (u32 (loc 0) + 8) <= 65524 ->
  exists Od fuel tr o sf,
    exec_s uo bo trees Env (S (S d)) path dc Od fuel (mkC loc [] mem glo ev) tr o /\ outst o sf
    /\ cmem sf = dec_end uo glo g mem (loc 0) /\ cglo sf = glo.
Proof using Hdc Hid Hfr Hfr0 Hclz.
  intros d path loc mem glo ev Hlive Hcap.
  set (l := loc 0) in *.
  set (Md := dec_mem mem l).
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_f := floc 1 [l]).
  assert (Hcapf : mle Md 4 (u32 (loc_f 0) + 8) <= 65524).
  { change (word Md (u32 l + 8) <= 65524). rewrite (word_ext Md mem (u32 l + 8)); [exact Hcap |].
    intros x Hx. unfold Md, dec_mem. apply stored_out. lia. }
  destruct (free_small_runs uo bo O0 loc_f [] Md glo 0%nat Hclz Hcapf (S (wts free_tree)) ltac:(lia))
    as (trf & ofr & sf & Rf & Outf & Mf & Gf & _).
  set (Od := mkO (fun _ : nat => cmem sf) (fun _ : nat => cglo sf) (fun (_ _ : nat) => 0)).
  destruct (dec_runs_end uo bo Od g ex fr loc [] mem glo ev Hlive (S (wts (dec_tree g ex fr))) ltac:(lia))
    as (tr0 & o & s' & Hrun & Outd & C28 & Cs & Em & Eg).
  exists Od, (S (wts (dec_tree g ex fr))), (map (rl rho) tr0), o, s'.
  split; [| split; [exact Outd |]].
  apply (exec_s_back uo bo trees Env rho (dec_tree g ex fr) (S d) path dc Od _ _ tr0 o Hdc eq_refl eq_refl Hid).
  - intros q x np nr Hin. rewrite dec_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | []]]; injection E as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y' Hin Hy. rewrite dec_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | []]]; injection E as <- <- <- <-.
    + exfalso. pose proof (in_calls_at tr0 28%nat y' Hy) as I. rewrite C28 in I. destruct I.
    + pose proof (in_calls_at tr0 46%nat y' Hy) as I.
      fold l in Cs.
      destruct (rv_below glo g l); [rewrite Cs in I; destruct I |].
      destruct (dc_last mem l); [| rewrite Cs in I; destruct I].
      destruct Cs as (S1 & M1 & E1 & G1).
      destruct (only_call tr0 46%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 46%nat y' _ Hy G1) as Yg.
      split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hfr0 |].
      exists O0, (S (wts free_tree)), trf, ofr, sf.
      split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
              exact (leaf_exec_s uo bo trees Env d (ev :: path) fr free_tree O0 _ _ trf ofr Hfr eq_refl eq_refl Rf) |].
      split; [exact Outf |]. split; [lia |].
      cbn [omem oglo Od]. split; [reflexivity |]. split; [reflexivity |].
      intros H01. discriminate H01.
  - change (loc 0) with l in Em, Eg. split.
    + unfold dec_end. rewrite Em.
      destruct (rv_below glo g l); [reflexivity |]. destruct (dc_last mem l); [| reflexivity].
      exact Mf.
    + rewrite Eg.
      destruct (rv_below glo g l); [reflexivity |]. destruct (dc_last mem l); [| reflexivity].
      exact Gf.
Qed.

End Dec.

Print Assumptions dec_exec_s.

Section Grow.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable Env : list nat -> orc.

Variable al cp dc gd exd fr : Z.
Variable rhod : nat -> nat.
Variable ta : list node.
Hypothesis Hcp : trees cp = Some copy_tree.
Hypothesis Hcp0 : 0 <= cp.
Hypothesis Hal : trees al = Some ta.
Hypothesis Hal0 : 0 <= al.
Hypothesis Haw : alloc_writes ta.
Hypothesis Hdc : trees dc = Some (repos rhod (dec_tree gd exd fr)).
Hypothesis Hdc0 : 0 <= dc.
Hypothesis Hid : forall p q, In p (poss (dec_tree gd exd fr)) -> In q (poss (dec_tree gd exd fr)) ->
  rhod p = rhod q -> p = q.
Hypothesis Hfr : trees fr = Some free_tree.
Hypothesis Hfr0 : 0 <= fr.
Hypothesis Hclz : clz_means uo.

Theorem push8_full_strict : forall f path loc mem glo ev r,
  trees f = Some (push8_tree al cp dc) ->
  let l := loc 0 in
  let len := p8_len mem l in
  p8_full mem l = true ->
  alloc_run_s uo bo ta (Env (ev :: path)) mem glo (p8_newcap mem l) r ->
  u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
  (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
  p8_cap mem l <= 65524 ->
  (under_then uo bo ta (Env (ev :: path)) mem glo (p8_newcap mem l) gd l \/ dc_none mem l = false) ->
  exists d Or fuel tr s',
    exec_s uo bo trees Env (S (S d)) path f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S (S (S ev))
    /\ alloc_answer uo bo ta Or ev mem glo (p8_newcap mem l) /\ oval Or ev 0%nat = r
    /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (p8_newcap mem l)
    /\ good (omem Or ev) (u32 r + 12) (u32 l + 12) (u32 len) (omem Or (S ev))
    /\ omem Or (S (S ev)) = dec_end uo (oglo Or ev) gd (p8_put (omem Or (S ev)) r len (loc 1)) l
    /\ cmem s' = omem Or (S (S ev)) /\ cglo s' = oglo Or ev.
Proof using tbl Hcp Hcp0 Hal Hal0 Haw Hdc Hdc0 Hid Hfr Hfr0 Hclz.
  intros f path loc mem glo ev r Hf l len Hfull
         (fa & tra & oa & sa & resta & Ra & Tma & Outa & Sa & Fra)
         Hfit Hsrc Hr100 Hl100 Hdis Hcap Hcnt.
  set (O1 := Env (ev :: path)) in *.
  set (s0 := mkC (floc 1 [p8_newcap mem l]) [] mem glo 0%nat) in *.
  assert (Em0 : cmem s0 = mem) by reflexivity.
  assert (Eg0 : cglo s0 = glo) by reflexivity.
  assert (El0 : cloc s0 0 = p8_newcap mem l) by reflexivity.
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  set (v := loc 1).
  set (A := cmem sa).
  set (gA := cglo sa).
  assert (HA : forall x, ~ (48 <= x < 100) -> ~ (u32 r <= x < u32 r + 12) -> A x = mem x).
  { intros x H1 H2. unfold A. exact (Fra x H1 H2). }
  (* the copy *)
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_c := floc 3 [len; add32 l 12; add32 r 12]).
  assert (E12r : u32 (add32 r 12) = u32 r + 12) by (apply add32_small; lia).
  assert (E12l : u32 (add32 l 12) = u32 l + 12) by (apply add32_small; lia).
  destruct (copy_lands uo bo O0 loc_c A gA 0%nat
              ltac:(change (u32 (add32 r 12) + u32 len <= M32); lia)
              ltac:(change (u32 (add32 l 12) + u32 len < M32); lia)
              ltac:(change (u32 (add32 r 12) + u32 len <= u32 (add32 l 12)
                            \/ u32 (add32 l 12) + u32 len <= u32 (add32 r 12)); lia))
    as (locc & Cm & Hgood & Hall).
  change (good A (u32 (add32 r 12)) (u32 (add32 l 12)) (u32 len) Cm) in Hgood.
  destruct (Hall []) as (Fc & trc & Rc).
  pose proof (p8_put_grown A Cm l r len v Hfit Hsrc Hgood) as (_ & _ & _ & G4).
  set (M3 := p8_put Cm r len v) in *.
  assert (HM3 : forall x, u32 l <= x < u32 l + 12 -> M3 x = mem x).
  { intros x Hx. rewrite G4 by lia. apply HA; lia. }
  (* the old list given up *)
  set (loc_d := floc 1 [l]).
  destruct (dec_exec_s uo bo trees Env dc gd exd fr rhod Hdc Hid Hfr Hfr0 Hclz 0%nat (S (S ev) :: path) loc_d M3 gA 0%nat
              ltac:(destruct Hcnt as [Hu | Hcnt];
                    [left; exact (Hu fa tra oa sa Ra Outa)
                    | right; change (dc_none M3 l = false); unfold dc_none, dc_left;
                      rewrite (word_ext M3 mem (u32 l + 0)) by (intros x Hx; apply HM3; lia); exact Hcnt])
              ltac:(change (word M3 (u32 l + 8) <= 65524);
                    rewrite (word_ext M3 mem (u32 l + 8)) by (intros x Hx; apply HM3; lia); exact Hcap))
    as (Od & fd & trd & od & sd & Exd & Outd & Emd & Egd).
  (* the answers: the ends of the three *)
  set (Or := mkO (pick3 ev A Cm (cmem sd)) (pick3 ev gA gA (cglo sd)) (fun e (_ : nat) => pick3 ev r 0 0 e)).
  assert (Om0 : omem Or ev = A) by apply pick3_0.
  assert (Om1 : omem Or (S ev) = Cm) by apply pick3_1.
  assert (Om2 : omem Or (S (S ev)) = cmem sd) by apply pick3_2.
  assert (Og0 : oglo Or ev = gA) by apply pick3_0.
  assert (Og1 : oglo Or (S ev) = gA) by apply pick3_1.
  assert (Og2 : oglo Or (S (S ev)) = cglo sd) by apply pick3_2.
  assert (Ov0 : oval Or ev 0%nat = r) by apply pick3_0.
  (* the routine's own run *)
  destruct (push8_halts uo bo Or al cp dc (mkC loc [] mem glo ev) eq_refl 64%nat ltac:(lia)) as (tr0 & s' & Hh).
  assert (Hrun : run uo bo Or 64%nat (push8_tree al cp dc) (mkC loc [] mem glo ev) = (tr0, ONext s')).
  { destruct Hh as [Hh | Hh]; [exact Hh |]. exfalso.
    pose proof (push8_ends uo bo Or al cp dc 64%nat _ tr0 _ Hh eq_refl s' eq_refl) as P.
    cbn [cloc cmem cglo cev] in P. unfold push8_post in P. cbv zeta in P. fold l in P. rewrite Hfull in P.
    destruct P as (_ & _ & _ & _ & _ & _ & _ & _ & _ & Eo & _). discriminate Eo. }
  pose proof (push8_ends uo bo Or al cp dc 64%nat _ tr0 _ Hrun eq_refl s' eq_refl) as P.
  cbn [cloc cmem cglo cev] in P. unfold push8_post in P. cbv zeta in P. fold l in P. rewrite Hfull in P.
  rewrite Om0, Ov0, Om1 in P.
  destruct P as (S1 & M1 & E1 & S2 & M2 & E2 & S3 & M3' & E3 & _ & Sst & Smm & Sgg & Sev).
  destruct (push8_glos uo bo Or al cp dc 64%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)
              ltac:(cbn [cmem cloc]; exact Hfull)) as (G1 & G2 & G3).
  cbn [cglo cev] in G1, G2, G3. rewrite Og0 in G2. rewrite Og1 in G3.
  exists 1%nat, Or, 64%nat, tr0, s'.
  split; [| split; [exact Sst | split; [exact Sev | split; [| split; [exact Ov0 |]]]]].
  3: { split; [exists fa, tra, oa, sa; split; [exact Ra |]; split; [exact Outa |]; split; [exact Om0 | exact Og0] |].
       split; [rewrite Om0, Om1; rewrite <- E12r, <- E12l; exact Hgood |].
       split; [rewrite Om2, Om1, Og0; exact Emd |].
       split; [exact Smm | rewrite Sgg, Og2, Egd, Og0; reflexivity]. }
  2: { exists O1, fa, s0, tra, oa, sa.
       split; [exact Ra |]. split; [exact Em0 |]. split; [exact Eg0 |]. split; [exact El0 |].
       split; [exists r, resta; split; [exact Sa | exact Fra] |]. split; [exact Outa |].
       split; [exact Om0 |]. split; [exact Og0 |].
       exists resta. rewrite Ov0. exact Sa. }
  cbn [exec_s]. exists (push8_tree al cp dc). split; [exact Hf |]. split; [exact Hrun |].
  split; [intros q0 y0 _ Hq0; destruct Hq0 |].
  intros q x np nr y' Hin Hy. rewrite push8_calls in Hin. cbn [In] in Hin.
  destruct Hin as [E | [E | [E | []]]]; injection E as <- <- <- <-.
  - (* the allocator *)
    destruct (only_call tr0 77%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 77%nat y' _ Hy G1) as Yg.
    split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hal0 |].
    exists O1, fa, tra, oa, sa.
    split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
            exact (quiet_exec_at uo bo trees Env 1 al ta (ev :: path) fa _ tra oa Hal Ra Tma) |].
    split; [exact Outa |]. split; [rewrite Sa; cbn [length]; lia |].
    rewrite Ye, Om0, Og0, Ov0. split; [reflexivity |]. split; [reflexivity |].
    intros _. rewrite Sa. reflexivity.
  - (* the copying routine *)
    destruct (only_call tr0 93%nat y' _ _ _ Hy S2 M2 E2) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 93%nat y' _ Hy G2) as Yg.
    split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hcp0 |].
    exists O0, Fc, trc, (ONext (mkC locc [] Cm gA 0%nat)), (mkC locc [] Cm gA 0%nat).
    split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
            exact (leaf_exec_s uo bo trees Env 1 (S ev :: path) cp copy_tree O0 Fc _ trc _ Hcp eq_refl eq_refl Rc) |].
    split; [reflexivity |]. split; [cbn [cstk length]; lia |].
    cbn [cmem cglo]. rewrite Ye, Om1, Og1. split; [reflexivity |]. split; [reflexivity |].
    intros H01. discriminate H01.
  - (* the routine that gives the old list up *)
    destruct (only_call tr0 117%nat y' _ _ _ Hy S3 M3' E3) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 117%nat y' _ Hy G3) as Yg.
    split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hdc0 |].
    exists Od, fd, trd, od, sd.
    split; [unfold frame; rewrite Ys, Ym, Yg, Ye; exact Exd |].
    split; [exact Outd |]. split; [lia |].
    rewrite Ye, Om2, Og2. split; [reflexivity |]. split; [reflexivity |].
    intros H01. discriminate H01.
Qed.

Theorem resv_short_strict : forall f ex g path loc mem glo ev r,
  trees f = Some (resv_tree al cp ex dc g) ->
  let l := loc 0 in
  let n := loc 1 in
  let len := rv_len mem l in
  rv_short mem l n = true ->
  alloc_run_s uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem l n) r ->
  u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
  (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
  rv_cap mem l <= 65524 ->
  (under_then uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem l n) g l \/ rv_shared mem l = false) ->
  (under_then uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem l n) gd l \/ dc_none mem l = false) ->
  exists d Or fuel tr s',
    exec_s uo bo trees Env (S (S d)) path f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S (S (S ev))
    /\ alloc_answer uo bo ta Or ev mem glo (rv_newcap mem l n) /\ oval Or ev 0%nat = r
    /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (rv_newcap mem l n)
    /\ good (omem Or ev) (u32 (add32 r 12)) (u32 (add32 l 12)) (u32 len) (omem Or (S ev))
    /\ omem Or (S (S ev)) = dec_end uo (oglo Or ev) gd (mstore (omem Or (S ev)) 4 (u32 r + 4) len) l
    /\ cmem s' = omem Or (S (S ev)) /\ cglo s' = oglo Or ev.
Proof using tbl Hcp Hcp0 Hal Hal0 Haw Hdc Hdc0 Hid Hfr Hfr0 Hclz.
  intros f ex g path loc mem glo ev r Hf l n len Hshort
         (fa & tra & oa & sa & resta & Ra & Tma & Outa & Sa & Fra)
         Hfit Hsrc Hr100 Hl100 Hdis Hcap Hsh Hcnt.
  set (O1 := Env (ev :: path)) in *.
  set (s0 := mkC (floc 1 [rv_newcap mem l n]) [] mem glo 0%nat) in *.
  assert (Em0 : cmem s0 = mem) by reflexivity.
  assert (Eg0 : cglo s0 = glo) by reflexivity.
  assert (El0 : cloc s0 0 = rv_newcap mem l n) by reflexivity.
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  set (A := cmem sa).
  set (gA := cglo sa).
  assert (HA : forall x, ~ (48 <= x < 100) -> ~ (u32 r <= x < u32 r + 12) -> A x = mem x).
  { intros x H1 H2. unfold A. exact (Fra x H1 H2). }
  (* the copy *)
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_c := floc 3 [len; add32 l 12; add32 r 12]).
  assert (E12l : u32 (add32 l 12) = u32 l + 12) by (apply add32_small; lia).
  assert (Hgood : exists locc Cm,
            good A (u32 (add32 r 12)) (u32 (add32 l 12)) (u32 len) Cm
            /\ forall st, exists F tr, run uo bo O0 F copy_tree (mkC loc_c st A gA 0%nat)
                                       = (tr, ONext (mkC locc st Cm gA 0%nat))).
  { destruct (Z.eq_dec (u32 len) 0) as [E0 | E0].
    - (* no element: wherever the block starts, the copy changes nothing *)
      destruct (copy_runs uo bo O0 loc_c A gA 0%nat
                  ltac:(change (u32 (add32 l 12) + u32 len < M32); lia)) as (locc & Cm & Hall).
      exists locc, Cm. split; [| exact Hall].
      destruct (Hall []) as (F & tr & E).
      pose proof (u32_range (add32 r 12)) as Bd. pose proof (u32_range (add32 l 12)) as Bs.
      exact (copy_ends uo bo O0 A (u32 (add32 r 12)) (u32 (add32 l 12)) (u32 len) ltac:(lia) ltac:(lia)
               F (mkC loc_c [] A gA 0%nat) tr _ E eq_refl eq_refl eq_refl eq_refl eq_refl
               (mkC locc [] Cm gA 0%nat) eq_refl).
    - assert (E12r : u32 (add32 r 12) = u32 r + 12) by (apply add32_small; lia).
      exact (copy_lands uo bo O0 loc_c A gA 0%nat
               ltac:(change (u32 (add32 r 12) + u32 len <= M32); lia)
               ltac:(change (u32 (add32 l 12) + u32 len < M32); lia)
               ltac:(change (u32 (add32 r 12) + u32 len <= u32 (add32 l 12)
                             \/ u32 (add32 l 12) + u32 len <= u32 (add32 r 12)); lia)). }
  destruct Hgood as (locc & Cm & Hgood & Hall).
  destruct (Hall []) as (Fc & trc & Rc).
  pose proof (rv_put_grown A Cm l r len Hfit Hsrc Hgood) as (_ & _ & G4).
  set (M2 := mstore Cm 4 (u32 r + 4) len) in *.
  assert (HM2 : forall x, u32 l <= x < u32 l + 12 -> M2 x = mem x).
  { intros x Hx. rewrite G4 by lia. apply HA; lia. }
  assert (Hns : rv_below gA g l = true \/ rv_shared M2 l = false).
  { destruct Hsh as [Hu | Hsh]; [left; exact (Hu fa tra oa sa Ra Outa) |]. right.
    unfold rv_shared. rewrite (word_ext M2 mem (u32 l + 0)) by (intros x Hx; apply HM2; lia). exact Hsh. }
  (* the old list given up *)
  set (loc_d := floc 1 [l]).
  destruct (dec_exec_s uo bo trees Env dc gd exd fr rhod Hdc Hid Hfr Hfr0 Hclz 0%nat (S (S ev) :: path) loc_d M2 gA 0%nat
              ltac:(destruct Hcnt as [Hu | Hcnt];
                    [left; exact (Hu fa tra oa sa Ra Outa)
                    | right; change (dc_none M2 l = false); unfold dc_none, dc_left;
                      rewrite (word_ext M2 mem (u32 l + 0)) by (intros x Hx; apply HM2; lia); exact Hcnt])
              ltac:(change (word M2 (u32 l + 8) <= 65524);
                    rewrite (word_ext M2 mem (u32 l + 8)) by (intros x Hx; apply HM2; lia); exact Hcap))
    as (Od & fd & trd & od & sd & Exd & Outd & Emd & Egd).
  (* the answers: the ends of the three *)
  set (Or := mkO (pick3 ev A Cm (cmem sd)) (pick3 ev gA gA (cglo sd)) (fun e (_ : nat) => pick3 ev r 0 0 e)).
  assert (Om0 : omem Or ev = A) by apply pick3_0.
  assert (Om1 : omem Or (S ev) = Cm) by apply pick3_1.
  assert (Om2 : omem Or (S (S ev)) = cmem sd) by apply pick3_2.
  assert (Og0 : oglo Or ev = gA) by apply pick3_0.
  assert (Og1 : oglo Or (S ev) = gA) by apply pick3_1.
  assert (Og2 : oglo Or (S (S ev)) = cglo sd) by apply pick3_2.
  assert (Ov0 : oval Or ev 0%nat = r) by apply pick3_0.
  (* the routine's own run *)
  destruct (resv_halts uo bo Or al cp ex dc g (mkC loc [] mem glo ev) eq_refl 63%nat ltac:(lia))
    as (tr0 & o & Hrun & Ho).
  pose proof (resv_ends uo bo Or al cp ex dc g 63%nat _ tr0 o Hrun eq_refl Ho) as P.
  cbn [cloc cmem cglo cev] in P. unfold resv_post in P. cbv zeta in P. fold l n in P. rewrite Hshort in P.
  rewrite Om0, Ov0, Om1, Og1 in P. fold len in P. fold M2 in P.
  destruct P as (S1 & M1 & E1 & S2 & M2' & E2 & Rest).
  assert (Give : rv_giveup Or l r M2 ev tr0 o).
  { destruct (rv_below gA g l) eqn:Eb; [exact Rest |].
    destruct Hns as [Hb | Hns]; [discriminate Hb |]. rewrite Hns in Rest. exact Rest. }
  destruct Give as (C106 & S4 & M4 & E4 & s' & Eo & Sst & Smm & Sgg & Sev). subst o.
  destruct (resv_glos uo bo Or al cp ex dc g 63%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)
              ltac:(cbn [cmem cloc]; exact Hshort)) as (G1 & G2 & G3).
  cbn [cglo cev] in G1, G2, G3. rewrite Og0 in G2. rewrite Og1 in G3.
  exists 1%nat, Or, 63%nat, tr0, s'.
  split; [| split; [exact Sst | split; [exact Sev | split; [| split; [exact Ov0 |]]]]].
  3: { split; [exists fa, tra, oa, sa; split; [exact Ra |]; split; [exact Outa |]; split; [exact Om0 | exact Og0] |].
       split; [rewrite Om0, Om1; exact Hgood |].
       split; [rewrite Om2, Om1, Og0; exact Emd |].
       split; [exact Smm | rewrite Sgg, Og2, Egd, Og0; reflexivity]. }
  2: { exists O1, fa, s0, tra, oa, sa.
       split; [exact Ra |]. split; [exact Em0 |]. split; [exact Eg0 |]. split; [exact El0 |].
       split; [exists r, resta; split; [exact Sa | exact Fra] |]. split; [exact Outa |].
       split; [exact Om0 |]. split; [exact Og0 |].
       exists resta. rewrite Ov0. exact Sa. }
  cbn [exec_s]. exists (resv_tree al cp ex dc g). split; [exact Hf |]. split; [exact Hrun |].
  split; [intros q0 y0 _ Hq0; destruct Hq0 |].
  intros q x np nr y' Hin Hy. rewrite resv_calls in Hin. cbn [In] in Hin.
  destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- <- <- <-.
  - (* the allocator *)
    destruct (only_call tr0 63%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 63%nat y' _ Hy G1) as Yg.
    split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hal0 |].
    exists O1, fa, tra, oa, sa.
    split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
            exact (quiet_exec_at uo bo trees Env 1 al ta (ev :: path) fa _ tra oa Hal Ra Tma) |].
    split; [exact Outa |]. split; [rewrite Sa; cbn [length]; lia |].
    rewrite Ye, Om0, Og0, Ov0. split; [reflexivity |]. split; [reflexivity |].
    intros _. rewrite Sa. reflexivity.
  - (* the copying routine *)
    destruct (only_call tr0 79%nat y' _ _ _ Hy S2 M2' E2) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 79%nat y' _ Hy G2) as Yg.
    split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hcp0 |].
    exists O0, Fc, trc, (ONext (mkC locc [] Cm gA 0%nat)), (mkC locc [] Cm gA 0%nat).
    split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
            exact (leaf_exec_s uo bo trees Env 1 (S ev :: path) cp copy_tree O0 Fc _ trc _ Hcp eq_refl eq_refl Rc) |].
    split; [reflexivity |]. split; [cbn [cstk length]; lia |].
    cbn [cmem cglo]. rewrite Ye, Om1, Og1. split; [reflexivity |]. split; [reflexivity |].
    intros H01. discriminate H01.
  - (* the trap's call: not come to *)
    exfalso. pose proof (in_calls_at tr0 106%nat y' Hy) as I. rewrite C106 in I. destruct I.
  - (* the routine that gives the old list up *)
    destruct (only_call tr0 112%nat y' _ _ _ Hy S4 M4 E4) as (Ys & Ym & Ye).
    pose proof (G3 y' (in_calls_at tr0 112%nat y' Hy)) as Yg.
    split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hdc0 |].
    exists Od, fd, trd, od, sd.
    split; [unfold frame; rewrite Ys, Ym, Yg, Ye; exact Exd |].
    split; [exact Outd |]. split; [lia |].
    rewrite Ye, Om2, Og2. split; [reflexivity |]. split; [reflexivity |].
    intros H01. discriminate H01.
Qed.

End Grow.

Print Assumptions push8_full_strict.
Print Assumptions resv_short_strict.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* The global the releasing routine `dc` tests a block against (the floor):
   the first global its tree reads. *)
Definition floor_of (wasm : list Z) (dc gd : Z) : Prop :=
  exists td, tab (module_trees wasm) dc = Some td /\ first_gget td = Some gd.

Lemma floor_one : forall wasm dc g g', floor_of wasm dc g -> floor_of wasm dc g' -> g = g'.
Proof.
  intros wasm dc g g' (td & T & G) (td' & T' & G'). rewrite T in T'. injection T' as <-.
  rewrite G in G'. injection G' as <-. reflexivity.
Qed.

Theorem push8s_heap_strict : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta gd, tab (module_trees wasm) al = Some ta /\ floor_of wasm dc gd /\
  forall uo bo Env, clz_means uo ->
  forall path loc mem glo ev r,
    let l := loc 0 in
    let len := p8_len mem l in
    p8_full mem l = true ->
    alloc_run_s uo bo ta (Env (ev :: path)) mem glo (p8_newcap mem l) r ->
    u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    p8_cap mem l <= 65524 ->
    (under_then uo bo ta (Env (ev :: path)) mem glo (p8_newcap mem l) gd l \/ dc_none mem l = false) ->
    exists d Or fuel tr s',
      exec_s uo bo (tab (module_trees wasm)) Env (S (S d)) path f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ alloc_answer uo bo ta Or ev mem glo (p8_newcap mem l) /\ oval Or ev 0%nat = r
      /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (p8_newcap mem l)
      /\ good (omem Or ev) (u32 r + 12) (u32 l + 12) (u32 len) (omem Or (S ev))
      /\ omem Or (S (S ev)) = dec_end uo (oglo Or ev) gd (p8_put (omem Or (S ev)) r len (loc 1)) l
      /\ cmem s' = omem Or (S (S ev)) /\ cglo s' = oglo Or ev.
Proof.
  intros wasm cs f al cp dc H. unfold push8s_heap in H.
  apply in_map_iff in H. destruct H as ([[[f' al'] cp'] dc'] & E & _).
  injection E as -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E2]. apply andb_true_iff in E. destruct E as [E1 Ea].
  destruct (alloc_shape_at wasm al Ea) as (A0 & ta & Ta & Aw).
  destruct (dec_shape_inj wasm dc E2) as (D0 & rhod & gd & exd & fr & Td & Hid & F0 & Tf).
  assert (Hw : In ((f, al, cp, dc), true) (push8s_all wasm [(f, al, cp, dc)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold push8s_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([[[f' al'] cp'] dc'] & E & _).
  injection E as -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E3 E4].
  destruct (tab_at wasm f _ E3) as [_ T1]. destruct (tab_at wasm cp _ E4) as [Hc0 T2].
  exists ta, gd. split; [exact Ta |].
  split; [exists (repos rhod (dec_tree gd exd fr)); split; [exact Td | reflexivity] |].
  intros uo bo Env Hclz path loc mem glo ev r.
  exact (push8_full_strict uo bo (tab (module_trees wasm)) [] Env al cp dc gd exd fr rhod ta
           T2 Hc0 Ta A0 Aw Td D0 Hid Tf F0 Hclz f path loc mem glo ev r T1).
Qed.

Theorem module_push8_runs : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall path loc mem glo ev r,
    let l := loc 0 in
    let v := loc 1 in
    let len := p8_len mem l in
    p8_full mem l = true ->
    alloc_run_s uo bo ta (Env (ev :: path)) mem glo (p8_newcap mem l) r ->
    u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    p8_cap mem l <= 65524 -> dc_none mem l = false ->
    exists d tr s' F,
      (forall fuel, (F <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r]
      /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 l + 12 + i))
      /\ (forall j, 0 <= j < 8 -> mbyte (cmem s') (u32 r + 12 + u32 len + j) = (v / 256 ^ j) mod 256)
      /\ word (cmem s') (u32 r + 4) = (u32 len + 8) mod M32
      /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len + 8) -> ~ (u32 l <= a < u32 l + 4) ->
            ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs f al cp dc H.
  destruct (push8s_heap_strict wasm cs f al cp dc H) as (ta & gd & Ta & _ & Runs).
  destruct (push8s_heap_grown wasm cs f al cp dc H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Env Tgt Hclz path loc mem glo ev r l v len Hfull Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap Hcnt.
  destruct (Runs uo bo Env Hclz path loc mem glo ev r Hfull Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap (or_intror Hcnt))
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov & _).
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hfull Hans Hfit Hsrc Hr100 Hl100 Hdis Hcap).
  destruct R as (_ & _ & R1 & R2 & R3 & R4).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f Or fuel _ tr _ s' He eq_refl)
    as (F & HF).
  exists (S (S d)), tr, s', F.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 | exact R4].
Qed.

Theorem resvs_heap_strict : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta gd, tab (module_trees wasm) al = Some ta /\ floor_of wasm dc gd /\
  forall uo bo Env, clz_means uo ->
  forall path loc mem glo ev r,
    let l := loc 0 in
    let n := loc 1 in
    let len := rv_len mem l in
    rv_short mem l n = true ->
    alloc_run_s uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem l n) r ->
    u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    rv_cap mem l <= 65524 ->
    (under_then uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem l n) g l \/ rv_shared mem l = false) ->
    (under_then uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem l n) gd l \/ dc_none mem l = false) ->
    exists d Or fuel tr s',
      exec_s uo bo (tab (module_trees wasm)) Env (S (S d)) path f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ alloc_answer uo bo ta Or ev mem glo (rv_newcap mem l n) /\ oval Or ev 0%nat = r
      /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (rv_newcap mem l n)
      /\ good (omem Or ev) (u32 (add32 r 12)) (u32 (add32 l 12)) (u32 len) (omem Or (S ev))
      /\ omem Or (S (S ev)) = dec_end uo (oglo Or ev) gd (mstore (omem Or (S ev)) 4 (u32 r + 4) len) l
      /\ cmem s' = omem Or (S (S ev)) /\ cglo s' = oglo Or ev.
Proof.
  intros wasm cs f al cp ex dc g H. unfold resvs_heap in H.
  apply in_map_iff in H. destruct H as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
  injection E as -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E2]. apply andb_true_iff in E. destruct E as [E1 Ea].
  destruct (alloc_shape_at wasm al Ea) as (A0 & ta & Ta & Aw).
  destruct (dec_shape_inj wasm dc E2) as (D0 & rhod & gd & exd & fr & Td & Hid & F0 & Tf).
  assert (Hw : In ((f, al, cp, ex, dc, g), true) (resvs_all wasm [(f, al, cp, ex, dc, g)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold resvs_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
  injection E as -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E3 E4].
  destruct (tab_at wasm f _ E3) as [_ T1]. destruct (tab_at wasm cp _ E4) as [Hc0 T2].
  exists ta, gd. split; [exact Ta |].
  split; [exists (repos rhod (dec_tree gd exd fr)); split; [exact Td | reflexivity] |].
  intros uo bo Env Hclz path loc mem glo ev r.
  exact (resv_short_strict uo bo (tab (module_trees wasm)) [] Env al cp dc gd exd fr rhod ta
           T2 Hc0 Ta A0 Aw Td D0 Hid Tf F0 Hclz f ex g path loc mem glo ev r T1).
Qed.

Theorem module_resv_runs : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall path loc mem glo ev r,
    let l := loc 0 in
    let n := loc 1 in
    let len := rv_len mem l in
    rv_short mem l n = true ->
    alloc_run_s uo bo ta (Env (ev :: path)) mem glo (rv_newcap mem l n) r ->
    u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    rv_cap mem l <= 65524 -> rv_shared mem l = false -> dc_none mem l = false ->
    exists d tr s' F,
      (forall fuel, (F <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r]
      /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 l + 12 + i))
      /\ word (cmem s') (u32 r + 4) = u32 len
      /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len) -> ~ (u32 l <= a < u32 l + 4) ->
            ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs f al cp ex dc g H.
  destruct (resvs_heap_strict wasm cs f al cp ex dc g H) as (ta & gd & Ta & _ & Runs).
  destruct (resvs_heap_grown wasm cs f al cp ex dc g H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Env Tgt Hclz path loc mem glo ev r l n len Hshort Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap Hsh Hcnt.
  destruct (Runs uo bo Env Hclz path loc mem glo ev r Hshort Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap
              (or_intror Hsh) (or_intror Hcnt))
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov & _).
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hshort Hans Hfit Hsrc Hr100 Hl100 Hdis Hcap).
  destruct R as (_ & _ & R1 & R2 & R3).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt _ path f Or fuel _ tr _ s' He eq_refl)
    as (F & HF).
  exists (S (S d)), tr, s', F.
  split; [exact HF |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 | exact R3].
Qed.

Print Assumptions floor_one.
Print Assumptions push8s_heap_strict.
Print Assumptions module_push8_runs.
Print Assumptions resvs_heap_strict.
Print Assumptions module_resv_runs.
