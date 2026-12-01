(* Almide trust spine — a put on a FULL table: THE MODULE'S OWN EXECUTION is
   there, and ends in the table's invariant at the new block.

   GuardPartPutFullRuns.v exhibits an execution of the put that follows its
   three calls (the allocator, the free routine, the insert routine);
   GuardPartTreeGrow.v says every such execution ends in `tree_tab` of one
   more at the new block. Here the execution exhibited enters every function
   in its FRAME, so it is an `exec_s` and, by GuardPartModBack.v, the
   module's own:

     put_full_strict     the put on a full table, the allocator's run from
                         its frame a quiet one under the environment's table
                         of answers, its block apart from the table.
     msets_heap_full_strict
                         of a put the kernel's lists answer `true` for.
     module_put_full_runs
                         so on a `tab_inv c` without room: with fuel enough,
                         `mfun` (the module's own execution) ends, the new
                         block returned, in `tab_inv (c + 1)` there.

   NOT SAID: the allocator's premises (a quiet run from its frame; its block
   apart from the table and in the address space) -- premises here;
   theorems on a heap in the invariant: GuardPartHeap.v, GuardPartHeapPut.v;
   blocks over 65,536 bytes. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardPartFreeTop GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv
  GuardPartModExec GuardPartModBack GuardPartStrictNew GuardPartStrictBal GuardPartStrictIns GuardPartStrictPut.
Import ListNotations.
Open Scope Z_scope.

Section Full.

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

(* The allocator: a tree `alloc_writes` holds of. The free routine. *)
Variable ta : list node.
Hypothesis Hal : trees al = Some ta.
Hypothesis Hal0 : 0 <= al.
Hypothesis Haw : alloc_writes ta.
Hypothesis Hdc : trees dc = Some free_tree.
Hypothesis Hdc0 : 0 <= dc.
Hypothesis Hclz : clz_means uo.

(* The allocator's quiet run, as an execution entered in its frame, at any
   depth. *)
Lemma quiet_exec_at : forall d g tg apath fuel s tra oa,
  trees g = Some tg ->
  run uo bo (Env apath) fuel tg s = (tra, oa) ->
  (forall q y, In (q, y) tra -> ~ In q (wild tg)) ->
  exec_s uo bo trees Env (S d) apath g (Env apath) fuel s tra oa.
Proof using.
  intros d g tg apath fuel s tra oa Hg Ra Tm.
  cbn [exec_s]. exists tg. split; [exact Hg |]. split; [exact Ra |].
  split; [intros q y _ _; apply agree_refl |].
  intros q x np nr y Hc0' Hy. exfalso. exact (Tm q y Hy (calls_wild tg q x np nr Hc0')).
Qed.

Theorem put_full_strict : forall t mem c (rk : Z -> nat) path loc glo ev r,
  let n := ms_size mem t in
  tab_ok c t mem -> ms_cap mem t = c -> arr_fits c t ->
  (forall i, 1 <= i <= c ->
     (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
  loc 0 = t -> ms_room mem t = false ->
  quiet_alloc_s uo bo ta (Env (ev :: path)) mem glo n r ->
  arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
  (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
  word mem (u32 t + 8) <= 65524 ->
  exists d Or fuel tr s',
    exec_s uo bo trees Env d path fm Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S (S (S ev))
    /\ alloc_answer uo bo ta Or ev mem glo n /\ oval Or ev 0%nat = r
    /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo n
    /\ omem Or (S ev) = (if fr_tiny (ms_grown (omem Or ev) mem t r) t then ms_grown (omem Or ev) mem t r
                         else fr_mem uo (ms_grown (omem Or ev) mem t r) t)
    /\ cglo s' = oglo Or ev.
Proof using tbl Hm Hf Hb Hra Hrb Hc Hcc Hco Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Him Hif Hib Hal Hal0 Haw Hdc Hdc0 Hclz.
  intros t mem c rk path loc glo ev r n HT Ecap Ft Hrk Ht Hroom
         (fa & tra & oa & sa & resta & Ra & Tma & Outa & Sa)
         Fp Hp100 Ht100 Hab Hcap.
  set (O1 := Env (ev :: path)) in *.
  set (s0 := mkC (floc 1 [n]) [] mem glo 0%nat) in *.
  assert (Em0 : cmem s0 = mem) by reflexivity.
  assert (Eg0 : cglo s0 = glo) by reflexivity.
  assert (El0 : cloc s0 0 = n) by reflexivity.
  pose proof (u32_range t) as Bt. pose proof (u32_range r) as Bp.
  assert (C0 : 0 <= c) by (rewrite <- Ecap; unfold ms_cap; apply word_range).
  assert (Frc : arr_fits c r) by (unfold arr_fits in *; lia).
  (* 1. the allocator's run: where it writes *)
  set (A := cmem sa).
  set (gA := cglo sa).
  assert (HA : forall x, ~ (48 <= x < 100) -> ~ (u32 r <= x < u32 r + 12) -> A x = mem x).
  { destruct (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) as (r' & rest' & Sst' & Fr).
    rewrite Sa in Sst'. injection Sst' as <- _.
    intros x H1 H2. unfold A. rewrite (Fr x H1 H2). rewrite Em0. reflexivity. }
  (* 2. the memory handed to the free routine, and the free routine's run *)
  set (G := ms_grown A mem t r).
  assert (HG : forall x, ~ (u32 r + 12 <= x < u32 r + 36 + 16 * (c + 1)) -> G x = A x)
    by (intros x Hx; exact (grown_out A mem t r c x Ecap Frc C0 Hx)).
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_f := floc 1 [t]).
  assert (Hcapf : mle G 4 (u32 (loc_f 0) + 8) <= 65524).
  { change (word G (u32 t + 8) <= 65524). rewrite (word_ext G mem (u32 t + 8)); [exact Hcap |].
    intros x Hx. rewrite HG by lia. apply HA; lia. }
  destruct (free_small_runs uo bo O0 loc_f [] G gA 0%nat Hclz Hcapf (S (wts free_tree)) ltac:(lia))
    as (trf & ofr & sf & Rf & Outf & Mf & Gf & Ef).
  set (Fm := if fr_tiny G t then G else fr_mem uo G t).
  change (cmem sf = Fm) in Mf.
  assert (HFm : forall z, ~ (u32 t + 12 <= z < u32 t + 16) -> ~ (48 <= z < 100) -> Fm z = G z).
  { intros z H1 H2.
    pose proof (free_small_block_top uo bo O0 (S (wts free_tree)) (mkC loc_f [] G gA 0%nat) trf ofr Hclz Hcapf Rf)
      as Hsm.
    destruct (free_writes uo bo O0 (S (wts free_tree)) (mkC loc_f [] G gA 0%nat) trf ofr Rf Hsm z H1 H2)
      as [_ Fz].
    rewrite <- Mf. exact (Fz sf Outf). }
  (* 3. the new table, in the memory the insert routine is called in *)
  destruct (grown_tab_ok mem A Fm t r c HT Ecap Ft Frc
              ltac:(intros x Hx; apply HA; lia)
              ltac:(intros x Hx; apply HFm; lia)) as (W & HTp).
  destruct HTp as (Ecp & HKp & Hrootp).
  assert (Hrkp : forall i, 1 <= i <= c ->
            (rk (word Fm (u32 r + 16 * i + 40)) < rk i)%nat /\ (rk (word Fm (u32 r + 16 * i + 44)) < rk i)%nat).
  { intros i Hi. destruct (Hrk i Hi) as [R1 R2].
    replace (u32 r + 16 * i + 40) with (u32 r + (16 * i + 40)) by lia.
    replace (u32 r + 16 * i + 44) with (u32 r + (16 * i + 44)) by lia.
    rewrite !W by lia.
    replace (u32 t + (16 * i + 40)) with (u32 t + 16 * i + 40) by lia.
    replace (u32 t + (16 * i + 44)) with (u32 t + 16 * i + 44) by lia.
    split; assumption. }
  (* 4. the insert routine's execution on it *)
  set (root := word Fm (u32 r + 24)) in *.
  set (loc' := floc 7 [ms_key Fm (loc 1) (loc 2) (loc 3) (loc 4); loc 4; loc 3; loc 2; loc 1; root; r; r]).
  assert (Ur : u32 (loc' 1) = root) by (change (loc' 1) with root; apply word_u32).
  set (k := S (rk root)).
  destruct (ins_strict_at uo bo trees tbl Env f cmp bal ra rb tc rhof rhob Hf Hb Hra Hrb Hc Hcc Hco Hcr
              Hf0 Hb0 Hra0 Hrb0 Hc0 Hif Hib r Fm c rk Frc HKp Hrkp k (S (S ev) :: path) loc' [] gA 0%nat eq_refl
              ltac:(rewrite Ur; exact Hrootp) ltac:(rewrite Ur; unfold k; lia))
    as (O2 & F2 & tr2 & o2 & s2 & Ex2 & Out2 & G2 & r2 & rest2 & St2).
  (* 5. the answers: the ends of the three *)
  set (Or := mkO (pick3 ev A Fm (cmem s2)) (pick3 ev gA gA gA) (fun e (_ : nat) => pick3 ev r 0 r2 e)).
  assert (Om0 : omem Or ev = A) by apply pick3_0.
  assert (Om1 : omem Or (S ev) = Fm) by apply pick3_1.
  assert (Om2 : omem Or (S (S ev)) = cmem s2) by apply pick3_2.
  assert (Og0 : oglo Or ev = gA) by apply pick3_0.
  assert (Og1 : oglo Or (S ev) = gA) by apply pick3_1.
  assert (Og2 : oglo Or (S (S ev)) = gA) by apply pick3_2.
  assert (Ov0 : oval Or ev 0%nat = r) by apply pick3_0.
  assert (Ov2 : oval Or (S (S ev)) 0%nat = r2) by apply pick3_2.
  (* 6. the put's own run *)
  destruct (mset_halts uo bo Or al dc f (mkC loc [] mem glo ev) eq_refl 69%nat ltac:(lia)) as (tr0 & s' & Hrun).
  pose proof (mset_ends uo bo Or al dc f 69%nat _ tr0 _ Hrun eq_refl s' eq_refl) as P.
  cbn [cloc cmem cglo cev] in P. unfold mset_post in P. cbv zeta in P. rewrite Ht in P. rewrite Hroom in P.
  rewrite Om0, Ov0, Om1 in P.
  destruct P as (S1 & M1 & E1 & S2 & M2 & E2 & S3 & M3 & E3 & _ & Sst & _ & Sgl & Sev).
  destruct (mset_glos uo bo Or al dc f 69%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)
              ltac:(cbn [cmem cloc]; rewrite Ht; exact Hroom)) as (G1 & G2' & G3).
  cbn [cglo cev] in G1, G2', G3. rewrite Og0 in G2'. rewrite Og1 in G3.
  exists (S (S (S k))), Or, 69%nat, (map (rl rhom) tr0), s'.
  split; [| split; [exact Sst | split; [exact Sev | split; [| split; [exact Ov0 |]]]]].
  3: { split; [exists fa, tra, oa, sa; split; [exact Ra |]; split; [exact Outa |]; split; [exact Om0 | exact Og0] |].
       split; [rewrite Om0; exact Om1 | rewrite Sgl, Og2, Og0; reflexivity]. }
  2: { exists O1, fa, s0, tra, oa, sa.
       split; [exact Ra |]. split; [exact Em0 |]. split; [exact Eg0 |]. split; [exact El0 |].
       split; [exact Tma |]. split; [exact Outa |].
       split; [exact Om0 |]. split; [exact Og0 |].
       exists resta. rewrite Ov0. exact Sa. }
  apply (exec_s_back uo bo trees Env rhom (mset_tree al dc f) (S (S k)) path fm Or 69%nat _ tr0
           (ONext s') Hm eq_refl eq_refl Him).
  - intros q x np nr Hin. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y' Hin Hy. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- <- <- <-.
    + (* the allocator *)
      destruct (only_call tr0 34%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 34%nat y' _ Hy G1) as Yg.
      split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hal0 |].
      exists O1, fa, tra, oa, sa.
      split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
              exact (quiet_exec_at (S k) al ta (ev :: path) fa _ tra oa Hal Ra Tma) |].
      split; [exact Outa |]. split; [rewrite Sa; cbn [length]; lia |].
      rewrite Ye, Om0, Og0, Ov0. split; [reflexivity |]. split; [reflexivity |].
      intros _. rewrite Sa. reflexivity.
    + (* the free routine *)
      destruct (only_call tr0 75%nat y' _ _ _ Hy S2 M2 E2) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 75%nat y' _ Hy G2') as Yg.
      split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hdc0 |].
      exists O0, (S (wts free_tree)), trf, ofr, sf.
      split; [unfold frame; rewrite Ys, Ym, Yg, Ye;
              exact (leaf_exec_s uo bo trees Env (S k) (S ev :: path) dc free_tree O0 _ _ trf ofr Hdc
                       eq_refl eq_refl Rf) |].
      split; [exact Outf |]. split; [lia |].
      rewrite Ye, Om1, Og1. split; [symmetry; exact Mf |]. split; [symmetry; exact Gf |].
      intros H01. discriminate H01.
    + (* the insert routine *)
      destruct (only_call tr0 123%nat y' _ _ _ Hy S3 M3 E3) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 123%nat y' _ Hy G3) as Yg.
      split; [rewrite Ys; cbn [length]; lia |]. split; [lia |]. split; [exact Hf0 |].
      exists O2, F2, tr2, o2, s2.
      split; [unfold frame; rewrite Ys, Ym, Yg, Ye; exact Ex2 |].
      split; [exact Out2 |]. split; [rewrite St2; cbn [length]; lia |].
      rewrite Ye, Om2, Og2, Ov2. split; [reflexivity |]. split; [symmetry; exact G2 |].
      intros _. rewrite St2. reflexivity.
Qed.

End Full.

Print Assumptions put_full_strict.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Theorem msets_heap_full_strict : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo Env, clz_means uo ->
  forall t mem c (rk : Z -> nat) path loc glo ev r,
    tab_ok c t mem -> ms_cap mem t = c -> arr_fits c t ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    loc 0 = t -> ms_room mem t = false ->
    quiet_alloc_s uo bo ta (Env (ev :: path)) mem glo (ms_size mem t) r ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word mem (u32 t + 8) <= 65524 ->
    exists d Or fuel tr s',
      exec_s uo bo (tab (module_trees wasm)) Env d path f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ alloc_answer uo bo ta Or ev mem glo (ms_size mem t) /\ oval Or ev 0%nat = r
      /\ alloc_end uo bo ta (Env (ev :: path)) Or ev mem glo (ms_size mem t)
      /\ omem Or (S ev) = (if fr_tiny (ms_grown (omem Or ev) mem t r) t then ms_grown (omem Or ev) mem t r
                           else fr_mem uo (ms_grown (omem Or ev) mem t r) t)
      /\ cglo s' = oglo Or ev.
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm. unfold msets_heap in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (heap_parts_at wasm al dc E2) as (A0 & D0 & Td & ta & Ta & Aw).
  assert (Hw : In ((f, al, dc, ins, cmp, bal, ra, rb), true)
                  (msets_whole wasm [(f, al, dc, ins, cmp, bal, ra, rb)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold msets_whole in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E _].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1' E2'].
  destruct (same_upto_inj wasm _ f E1') as (_ & rhom & T1 & Him).
  destruct (same_upto_inj wasm _ ins E2') as (I0 & rhof & T2 & Hif).
  destruct (same_upto_inj wasm _ bal E3) as (B0 & rhob & T3 & Hib).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  unfold cmps_all in Hcm. cbv zeta in Hcm.
  apply in_map_iff in Hcm. destruct Hcm as (c' & Ec & _). injection Ec as -> Ec.
  destruct (tab_at wasm cmp _ Ec) as [C0 T6].
  exists ta. split; [exact Ta |]. intros uo bo Env Hclz.
  exact (put_full_strict uo bo (tab (module_trees wasm)) [] Env f al dc ins cmp bal ra rb cmp_tree rhom rhof rhob
           T1 T2 T3 T4 T5 T6 eq_refl eq_refl (cmp_tree_runs uo bo) I0 B0 Ra0 Rb0 C0 Him Hif Hib
           ta Ta A0 Aw Td D0 Hclz).
Qed.

Theorem module_put_full_runs : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall t mem c path loc glo ev r,
    tab_inv c t mem -> loc 0 = t -> ms_room mem t = false ->
    quiet_alloc_s uo bo ta (Env (ev :: path)) mem glo (ms_size mem t) r ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word mem (u32 t + 8) <= 65524 ->
    exists d tr s' F,
      (forall fuel, (F <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev)
         = Some (tr, ONext s'))
      /\ cstk s' = [r]
      /\ tab_inv (c + 1) r (cmem s')
      /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
            ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm.
  destruct (msets_heap_full_strict wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta & Ta & Full).
  destruct (msets_heap_grow_tree wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta' & Ta' & Grow).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Env Tgt Hclz t mem c path loc glo ev r Inv Ht Hroom Hq Fp Hp100 Ht100 Hab Hcap.
  destruct (full_count c t mem Inv Hroom) as [Ecap C1].
  pose proof Inv as Inv0. destruct Inv0 as (HT & _ & _ & HB). rewrite Ecap in HB.
  destruct (tree_tab_ok c t HB c mem ltac:(lia) HT) as [Tok Rk].
  destruct (Full uo bo Env Hclz t mem c (fun j => Z.to_nat (fld mem t j 48)) path loc glo ev r
              Tok Ecap HB Rk Ht Hroom Hq Fp Hp100 Ht100 Hab Hcap)
    as (d & Or & fuel & tr & s' & He & Sst & _ & Hans & Ov & _).
  pose proof (exec_s_exec_r uo bo (tab (module_trees wasm)) tbl Env _ _ _ _ _ _ _ _ He) as Her.
  destruct d as [| d]; [destruct Her |].
  pose proof (Grow uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') Her eq_refl s' eq_refl c) as R.
  cbn [cloc cmem cglo cev] in R. rewrite Ht, Ov in R.
  specialize (R HT Ecap C1 HB Hroom Hans Fp Hp100 Ht100 Hab Hcap).
  destruct R as (T1 & Ecap' & _ & Fr).
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) path f Or fuel _ tr _ s' He eq_refl)
    as (F & HF).
  exists (S d), tr, s', F. split; [exact HF |]. split; [exact Sst |]. split; [| exact Fr].
  split; [exact T1 |]. rewrite Ecap'. split; [lia | split; [lia | exact Fp]].
Qed.

Print Assumptions msets_heap_full_strict.
Print Assumptions module_put_full_runs.
