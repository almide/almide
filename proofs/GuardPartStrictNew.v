(* Almide trust spine — the routine that makes an empty table: THE MODULE'S
   OWN EXECUTION is there, and ends in the table's invariant.

   GuardPartMNewRuns.v exhibits an execution that follows the routine's
   call of the allocator; GuardPartModBack.v says such an execution is the
   module's own when every function is entered in its frame (its operands,
   zeros, an empty stack). Here the execution exhibited IS so entered:

     alloc_run_s     the allocator's tree, run FROM ITS FRAME (the size
                     asked in local 0, every other local 0, an empty stack)
                     under a table of answers `O1`, comes to no call and
                     ends with `r` on its stack, every byte as it was but
                     the twelve at `r` and the list heads at 48..99. (A run
                     that grows memory may be such a run: GuardPartAllocGrow
                     .v. One that comes to no `memory.grow` and no loop is:
                     `bump_quiet_s`, `pop_quiet_s`.)
     exec_s_repos_back
                     a run of a tree whose calls are each followed from the
                     callee's frame is an `exec_s` of the function whose
                     tree is that tree with its start bytes replaced.
     mnew_runs_strict
                     so the routine has an `exec_s` -- the allocator
                     answered by the environment's table at its place --
                     ending in `tab_inv 0` at the block answered.
     module_mnew_runs
                     of a function the kernel's list `mnews_heap` answers
                     `true` for: with fuel enough, `mfun` (the module's own
                     execution) from an empty stack ends in a state whose
                     stack is the block and whose memory holds `tab_inv 0`
                     there.
     bump_quiet_s, pop_quiet_s
                     the premise holds on the allocator's two paths: from
                     the frontier (the environment's answer to its
                     `memory.size` leaving room), and from a class's list.

   NOT SAID: the allocator's block apart from what is live and in the
   address space (premises here; theorems on a heap in the invariant:
   GuardPartHeap.v, GuardPartHeapNew.v); the
   room asked at least one (the callers' premise). *)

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
  GuardPartAllocPop GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow
  GuardPartTreeInv GuardPartModExec GuardPartModBack.
Import ListNotations.
Open Scope Z_scope.

Definition alloc_run_s (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (ta : list node) (O1 : orc)
  (mem glo : Z -> Z) (n r : Z) : Prop :=
  exists fuel tra oa sa rest,
    run uo bo O1 fuel ta (mkC (floc 1 [n]) [] mem glo 0%nat) = (tra, oa)
    /\ (forall q x np nr y, In (q, x, np, nr) (calls ta) -> ~ In (q, y) tra)
    /\ outst oa sa /\ cstk sa = r :: rest
    /\ (forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> cmem sa z = mem z).

(* The answer at a call of the allocator is the end of THE run of its tree
   from its frame under the table of answers `O1`: the memory and the
   globals the caller goes on with are that run's. *)
Definition alloc_end (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (ta : list node) (O1 Or : orc) (e : nat)
  (mem glo : Z -> Z) (n : Z) : Prop :=
  exists fuel tra oa sa,
    run uo bo O1 fuel ta (mkC (floc 1 [n]) [] mem glo 0%nat) = (tra, oa)
    /\ outst oa sa /\ omem Or e = cmem sa /\ oglo Or e = cglo sa.

Section Strict.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable Env : list nat -> orc.

Theorem exec_s_repos_back : forall rho T0 d path f Or fuel s tr0 o,
  trees f = Some (repos rho T0) ->
  calls (repos rho T0) = map (rc rho) (calls T0) ->
  oposs (repos rho T0) = [] ->
  (forall p q, In p (poss T0) -> In q (poss T0) -> rho p = rho q -> p = q) ->
  (forall q x np nr, In (q, x, np, nr) (calls T0) -> In q (poss T0)) ->
  run uo bo Or fuel T0 s = (tr0, o) ->
  (forall q x np nr y, In (q, x, np, nr) (calls T0) -> In (q, y) tr0 ->
     (np <= length (cstk y))%nat /\ (nr <= 1)%nat /\ 0 <= x
     /\ exists O' fuel' tr' o' sf,
          exec_s uo bo trees Env d (cev y :: path) x O' fuel' (frame np y) tr' o'
          /\ outst o' sf /\ (nr <= length (cstk sf))%nat
          /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf
          /\ (nr = 1%nat -> oval Or (cev y) 0%nat = nth 0 (cstk sf) 0)) ->
  exec_s uo bo trees Env (S d) path f Or fuel s (map (rl rho) tr0) o.
Proof.
  intros rho T0 d path f Or fuel s tr0 o Hf Hc Hoth Hinj Hcp Hrun Hcalls.
  cbn [exec_s]. exists (repos rho T0). split; [exact Hf |].
  split; [rewrite run_repos, Hrun; reflexivity |].
  split; [intros q y _ Hq; rewrite Hoth in Hq; destruct Hq |].
  intros q x np nr y Hin Hy.
  rewrite Hc in Hin. apply in_map_iff in Hin. destruct Hin as ([[[q0 x0] np0] nr0] & E & Hin).
  cbn [rc] in E. injection E as <- <- <- <-.
  apply in_map_iff in Hy. destruct Hy as ([q1 y1] & E & Hy). unfold rl in E. cbn [fst snd] in E.
  injection E as E1 E2. subst y1.
  assert (Eq : q1 = q0).
  { apply Hinj; [exact (trace_poss uo bo Or fuel T0 s tr0 o Hrun q1 y Hy) | exact (Hcp q0 x0 np0 nr0 Hin) | exact E1]. }
  subst q1. exact (Hcalls q0 x0 np0 nr0 y Hin Hy).
Qed.

(* The allocator's quiet run from its frame, as an execution entered in
   its frame: it comes to no call, and what it asks of the table of
   answers it asks of the environment's. *)
Lemma quiet_exec_s : forall al ta apath fuel s tra oa,
  trees al = Some ta ->
  run uo bo (Env apath) fuel ta s = (tra, oa) ->
  (forall q x np nr y, In (q, x, np, nr) (calls ta) -> ~ In (q, y) tra) ->
  exec_s uo bo trees Env 1 apath al (Env apath) fuel s tra oa.
Proof.
  intros al ta apath fuel s tra oa Hal Ra Tm.
  cbn [exec_s]. exists ta. split; [exact Hal |]. split; [exact Ra |].
  split; [intros q y _ _; apply agree_refl |].
  intros q x np nr y Hc Hy. exfalso. exact (Tm q x np nr y Hc Hy).
Qed.

Variable fm al : Z.
Variable rho : nat -> nat.
Hypothesis Hm : trees fm = Some (repos rho (mnew_tree al)).
Hypothesis Him : forall p q, In p (poss (mnew_tree al)) -> In q (poss (mnew_tree al)) -> rho p = rho q -> p = q.

Variable ta : list node.
Hypothesis Hal : trees al = Some ta.
Hypothesis Hal0 : 0 <= al.
Hypothesis Haw : alloc_writes ta.

Theorem mnew_runs_strict : forall path loc mem glo ev r,
  alloc_run_s uo bo ta (Env (ev :: path)) mem glo (mn_size (loc 0)) r ->
  1 <= u32 (loc 0) -> arr_fits (u32 (loc 0)) r ->
  exists Or fuel tr s',
    exec_s uo bo trees Env 2 path fm Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S ev
    /\ tab_inv 0 r (cmem s') /\ ms_cap (cmem s') r = u32 (loc 0)
    /\ (forall a, ~ inblock (u32 (loc 0)) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
          cmem s' a = mem a)
    /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (mn_size (loc 0))
    /\ cmem s' = mn_mem (omem Or ev) r (loc 0) /\ cglo s' = oglo Or ev.
Proof using Hm Him Hal Hal0 Haw.
  intros path loc mem glo ev r (fa & tra & oa & sa & resta & Ra & Tma & Outa & Sa & Fra) Hcap HB.
  set (cap := loc 0) in *.
  set (A := cmem sa).
  set (gA := cglo sa).
  assert (HA : forall x, ~ (48 <= x < 100) -> ~ (u32 r <= x < u32 r + 12) -> A x = mem x).
  { intros x H1 H2. unfold A. exact (Fra x H1 H2). }
  set (Or := mkO (fun _ : nat => A) (fun _ : nat => gA) (fun (_ _ : nat) => r)).
  destruct (mnew_halts uo bo Or al (mkC loc [] mem glo ev) eq_refl 23%nat ltac:(lia)) as (tr0 & s' & Hrun).
  pose proof (mnew_ends uo bo Or al 23%nat _ tr0 _ Hrun eq_refl s' eq_refl) as P.
  cbn [cloc cmem cglo cev] in P. unfold mnew_post in P. cbv zeta in P. cbn [omem oglo oval Or] in P.
  destruct P as (S1 & M1 & E1 & _ & Sst & Sm & Sg & Sev).
  pose proof (mnew_glo uo bo Or al 23%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)) as G1. cbn [cglo] in G1.
  destruct (new_tab_room A r cap Hcap HB) as (TR & Ecap & Fr).
  pose proof (u32_range r) as Br. pose proof HB as HB'. unfold arr_fits in HB'.
  exists Or, 23%nat, (map (rl rho) tr0), s'.
  split; [| split; [exact Sst | split; [exact Sev |]]].
  - apply (exec_s_repos_back rho (mnew_tree al) 1%nat path fm Or 23%nat _ tr0 (ONext s') Hm eq_refl eq_refl Him).
    + intros q x np nr Hin. rewrite mnew_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E | []]; injection E as <- _ _ _; apply has_in; reflexivity.
    + exact Hrun.
    + intros q x np nr y' Hin Hy. rewrite mnew_calls in Hin. cbn [In] in Hin.
      destruct Hin as [E | []]; injection E as <- <- <- <-.
      destruct (only_call tr0 11%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 11%nat y' _ Hy G1) as Yg.
      split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hal0 |].
      exists (Env (ev :: path)), fa, tra, oa, sa.
      split; [| split; [exact Outa | split; [rewrite Sa; cbn [length]; lia |]]].
      * unfold frame. rewrite Ys, Ym, Yg, Ye.
        exact (quiet_exec_s al ta (ev :: path) fa _ tra oa Hal Ra Tma).
      * cbn [omem oglo oval Or]. split; [reflexivity |]. split; [reflexivity |].
        intros _. rewrite Sa. reflexivity.
  - assert (Sm' : cmem s' = mn_mem A r cap) by exact Sm.
    rewrite Sm'. split; [| split; [exact Ecap | split]].
    + split; [apply tree_new; lia |]. rewrite Ecap. split; [lia | split; [exact Hcap | exact HB]].
    + intros a Ha H1 H2. rewrite (Fr a Ha). apply HA; assumption.
    + split; [| split; [reflexivity | exact Sg]].
      exists fa, tra, oa, sa. split; [exact Ra |]. split; [exact Outa |]. split; reflexivity.
Qed.

End Strict.

Print Assumptions exec_s_repos_back.
Print Assumptions mnew_runs_strict.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Theorem module_mnew_runs : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl Env Tgt path loc mem glo ev r,
    alloc_run_s uo bo ta (Env (ev :: path)) mem glo (mn_size (loc 0)) r ->
    1 <= u32 (loc 0) -> arr_fits (u32 (loc 0)) r ->
    exists tr s' F,
      (forall fuel, (F <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r] /\ tab_inv 0 r (cmem s') /\ ms_cap (cmem s') r = u32 (loc 0)
      /\ (forall a, ~ inblock (u32 (loc 0)) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
            cmem s' a = mem a).
Proof.
  intros wasm cs f al H. unfold mnews_heap in H.
  apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (alloc_shape_at wasm al E2) as (A0 & ta & Ta & Aw).
  assert (Hw : In ((f, al), true) (mnews_all wasm [(f, al)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold mnews_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([f' al'] & E & _). injection E as -> -> E.
  destruct (same_upto_inj wasm _ f E) as (_ & rho & T1 & Him).
  exists ta. split; [exact Ta |].
  intros uo bo tbl Env Tgt path loc mem glo ev r Hq Hcap HB.
  destruct (mnew_runs_strict uo bo (tab (module_trees wasm)) Env f al rho T1 Him ta Ta A0 Aw
              path loc mem glo ev r Hq Hcap HB) as (Or & fuel & tr & s' & He & Sst & _ & Inv & Ecap & Fr & _).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 path f Or fuel _ tr _ s' He eq_refl)
    as (F & HF).
  exists tr, s', F. split; [exact HF |]. split; [exact Sst |]. split; [exact Inv |]. split; [exact Ecap | exact Fr].
Qed.

(* The premise, on the allocator's two paths. *)
Lemma bump_quiet_s : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo (O1 : orc) mem (glo : Z -> Z) n,
    al_over n = false -> al_classed uo (al_sz n) = true -> al_head uo mem (al_sz n) = 0 ->
    al_wrap uo (glo gl) (al_sz n) = false -> al_short uo (oval O1 0%nat 0%nat) (glo gl) (al_sz n) = false ->
    alloc_run_s uo bo ta O1 mem glo n (glo gl).
Proof.
  intros wasm al Ea.
  destruct (alloc_shape_bump wasm al Ea) as (ta & gl & Fa & Ta & Hbump).
  destruct (alloc_shape_at wasm al Ea) as (_ & ta0 & Ta0 & Aw). rewrite Ta in Ta0. injection Ta0 as <-.
  exists ta, gl. split; [exact Ta |].
  intros uo bo O1 mem glo n Hov Hcl Hh Hwr Hsh.
  destruct (Hbump uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Hh Hwr Hsh (S Fa) ltac:(lia))
    as (tra & sa & Ra & Tma & Sa & _).
  exists (S Fa), tra, (ONext sa), sa, [].
  split; [exact Ra |].
  split; [intros q x np nr y Hc Hy; exact (Tma q y Hy (calls_wild ta q x np nr Hc)) |].
  split; [reflexivity |]. split; [exact Sa |].
  destruct (Aw uo bo O1 (S Fa) _ tra (ONext sa) Ra Tma sa eq_refl) as (r' & rest' & Sst' & Fr).
  rewrite Sa in Sst'. injection Sst' as <- _. exact Fr.
Qed.

Lemma pop_quiet_s : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo (O1 : orc) mem (glo : Z -> Z) n,
    al_over n = false -> al_classed uo (al_sz n) = true -> is0 (al_head uo mem (al_sz n)) = false ->
    alloc_run_s uo bo ta O1 mem glo n (al_head uo mem (al_sz n)).
Proof.
  intros wasm al Ea.
  destruct (alloc_shape_pop wasm al Ea) as (ta & Fa & Ta & Hpop).
  destruct (alloc_shape_at wasm al Ea) as (_ & ta0 & Ta0 & Aw). rewrite Ta in Ta0. injection Ta0 as <-.
  exists ta. split; [exact Ta |].
  intros uo bo O1 mem glo n Hov Hcl Hh.
  destruct (Hpop uo bo O1 (floc 1 [n]) [] mem glo 0%nat Hov Hcl Hh (S Fa) ltac:(lia))
    as (tra & sa & Ra & Tma & Sa & _).
  exists (S Fa), tra, (ORet sa), sa, [].
  split; [exact Ra |].
  split; [intros q x np nr y Hc Hy; exact (Tma q y Hy (calls_wild ta q x np nr Hc)) |].
  split; [reflexivity |]. split; [exact Sa |].
  destruct (Aw uo bo O1 (S Fa) _ tra (ORet sa) Ra Tma sa eq_refl) as (r' & rest' & Sst' & Fr).
  rewrite Sa in Sst'. injection Sst' as <- _. exact Fr.
Qed.

Print Assumptions module_mnew_runs.
Print Assumptions bump_quiet_s.
Print Assumptions pop_quiet_s.
