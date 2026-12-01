(* Almide trust spine — the allocator takes a block off a size class's list:
   THERE IS such a run, and what it ends in.

   GuardPartAllocRuns.v follows the allocator's path from the frontier (the
   class's list empty). Here the other path of a size class is followed: the
   list NOT empty, the block at its head taken.

     al_pop_mem uo m n sz  what the path writes: the class's list head becomes
                           the word at the block's first payload word (the
                           next of the list), and the block's header is
                           written -- count 1, the length asked, the capacity
                           the class's block less twelve.

     alloc_pop_evals       when the size does not wrap, has a class, and the
                           class's list is NOT EMPTY: GuardPartEval.v's
                           `evals` of `alloc_tree` ends, in its return, with
                           the list's head on the stack, memory `al_pop_mem`,
                           the globals and the count of answers as they were
                           -- and every instruction it stood at is one of the
                           tree's own below byte 477, not the loop's, not the
                           growing of memory's.
     alloc_pop_runs        so with more fuel than the tree has instructions
                           the RUN of the tree is that, and it comes to none
                           of the tree's wild bytes.
     alloc_shape_pop       of a module's function `alloc_shape` answers `true`
                           for: its own tree has such a run.
     pop_quiet             ... which is a quiet run in the sense of
                           GuardPartPutFullRuns.v's `quiet_alloc`, ending
                           with the list's head.
     msets_heap_pop, mnews_heap_pop, push8s_heap_pop, resvs_heap_pop,
     concats_heap_pop      so the five routines that call the allocator have
                           their executions on this path too: the theorems of
                           GuardPartPutFullRuns.v, GuardPartMNewRuns.v,
                           GuardPartGrowRuns.v and GuardPartConcatRuns.v with
                           the block the list's head.

   NOT SAID: that the list's head is a block of the class, free, apart from
   every live block and from the caller's (the geometry stays a premise of
   each routine's theorem: it is the heap's invariant, not shown); that the
   word read at its first payload word is the list's next; the large list's
   path; the growing of memory's. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartMNewHeap
  GuardPartPutFullRuns GuardPartMNewRuns GuardPartGrowRuns GuardPartConcat GuardPartConcatHeap GuardPartConcatRuns.
Import ListNotations.
Open Scope Z_scope.

Definition shr32u (a b : Z) : Z := u32 a / 2 ^ (u32 b mod 32).

Definition al_pop_mem (uo : Z -> Z -> Z) (m : Z -> Z) (n sz : Z) : Z -> Z :=
  let h := al_head uo m sz in
  mstore (mstore (mstore (mstore m 4 (u32 (al_slot uo sz) + 0) (mle m 4 (u32 h + 12))) 4 (u32 h + 0) 1)
                 4 (u32 h + 4) n)
         4 (u32 h + 8) (sub32 (shl32 16 (shr32u (sub32 (al_slot uo sz) 48) 2)) 12).

Section Pop.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac al_norm :=
  cbv beta iota zeta delta [evals eval1 alloc_tree exit_of node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst].

Ltac al_nf c :=
  eval cbv beta iota zeta delta [evals eval1 alloc_tree exit_of node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst
    al_round al_over al_tiny al_cls al_classed al_slot al_head al_blk al_big al_end al_wrap al_short
    add32 sub32 mul32 shl32] in c.

Ltac al_pick c H :=
  let c' := al_nf c in
  match goal with
  | |- context [is0 (if c' then _ else _)] =>
      let E := fresh "E" in
      destruct c' eqn:E;
      [ try (exfalso; assert (X : c = true) by exact E; rewrite X in H; discriminate H)
      | try (exfalso; assert (X : c = false) by exact E; rewrite X in H; discriminate H) ]
  end;
  try change (is0 1) with false; try change (is0 0) with true; al_norm.

(* The list's head, tested as it was read: `H` says it is not 0. *)
Ltac al_some h H :=
  let h' := al_nf h in
  let E := fresh "E" in
  destruct (is0 h') eqn:E;
  [ exfalso; assert (X : is0 h = true) by exact E; rewrite H in X; discriminate X | ];
  al_norm.

Theorem alloc_pop_evals :
  forall p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev,
  let n := loc 0 in
  let sz := al_sz n in
  al_over n = false -> al_classed uo sz = true -> is0 (al_head uo mem sz) = false ->
  exists tr s',
    evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                              (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
          (mkC loc stk mem glo ev) = (tr, ORet s')
    /\ calm tr = true
    /\ cstk s' = [al_head uo mem sz] /\ cmem s' = al_pop_mem uo mem n sz
    /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev
         n sz Hov Hcl Hh.
  destruct (al_tiny n) eqn:Et.
  - assert (Esz : sz = 16) by (unfold sz, al_sz; rewrite Et; reflexivity).
    clearbody sz. subst sz. subst n.
    set (P := fun (tr : trace) (s' : cst) =>
                calm tr = true
                /\ cstk s' = [al_head uo mem 16] /\ cmem s' = al_pop_mem uo mem (loc 0) 16
                /\ cglo s' = glo /\ cev s' = ev).
    change (exists tr s',
              evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                        (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
                    (mkC loc stk mem glo ev) = (tr, ORet s') /\ P tr s').
    al_norm.
    al_pick (al_over (loc 0)) Hov.
    al_pick (al_tiny (loc 0)) Et.
    al_pick (al_classed uo 16) Hcl.
    al_some (al_head uo mem 16) Hh.
    eexists. eexists. split; [reflexivity |].
    unfold P. cbn [cstk cmem cglo cev].
    cbv beta zeta delta [al_pop_mem al_head al_slot al_cls shr32u add32 sub32 shl32].
    repeat split; reflexivity.
  - assert (Esz : sz = al_round n) by (unfold sz, al_sz; rewrite Et; reflexivity).
    clearbody sz. subst sz. subst n.
    set (P := fun (tr : trace) (s' : cst) =>
                calm tr = true
                /\ cstk s' = [al_head uo mem (al_round (loc 0))]
                /\ cmem s' = al_pop_mem uo mem (loc 0) (al_round (loc 0))
                /\ cglo s' = glo /\ cev s' = ev).
    change (exists tr s',
              evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                        (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
                    (mkC loc stk mem glo ev) = (tr, ORet s') /\ P tr s').
    al_norm.
    al_pick (al_over (loc 0)) Hov.
    al_pick (al_tiny (loc 0)) Et.
    al_pick (al_classed uo (al_round (loc 0))) Hcl.
    al_some (al_head uo mem (al_round (loc 0))) Hh.
    eexists. eexists. split; [reflexivity |].
    unfold P. cbn [cstk cmem cglo cev].
    cbv beta zeta delta [al_pop_mem al_head al_slot al_cls al_round shr32u add32 sub32 shl32].
    repeat split; reflexivity.
Qed.

End Pop.

Print Assumptions alloc_pop_evals.

(* ══ THE RUN ═══════════════════════════════════════════════════════════ *)

Theorem alloc_pop_runs :
  forall uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev,
  high (exit_of p1 q1 m1 x1 np1 nr1 r1) -> high (exit_of p2 q2 m2 x2 np2 nr2 r2) ->
  high (exit_of p3 q3 m3 x3 np3 nr3 r3) ->
  let n := loc 0 in
  let sz := al_sz n in
  al_over n = false -> al_classed uo sz = true -> is0 (al_head uo mem sz) = false ->
  forall f,
    (wts (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                     (exit_of p3 q3 m3 x3 np3 nr3 r3) gl) < f)%nat ->
    exists tr s',
      run uo bo O f (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
          (mkC loc stk mem glo ev) = (tr, ORet s')
      /\ (forall q y, In (q, y) tr ->
            ~ In q (wild (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                     (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)))
      /\ cstk s' = [al_head uo mem sz] /\ cmem s' = al_pop_mem uo mem n sz
      /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev
         H1 H2 H3 n sz Hov Hcl Hh f Hf.
  destruct (alloc_pop_evals uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3
              gl loc stk mem glo ev Hov Hcl Hh) as (tr & s' & E & Hc & Props).
  pose proof (calm_tame _ _ _ gl tr H1 H2 H3 Hc) as Tm.
  exists tr, s'. split; [| split; [exact Tm | exact Props]].
  apply evals_run_tame; [exact Hf | exact E |].
  intros q y Hq Hl. apply (Tm q y Hq). apply loops_wild. exact Hl.
Qed.

Print Assumptions alloc_pop_runs.

(* ══ OF A MODULE'S OWN ALLOCATOR ═══════════════════════════════════════ *)

Theorem alloc_shape_pop : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta F,
    tab (module_trees wasm) al = Some ta
    /\ forall uo bo O loc stk mem glo ev,
       let n := loc 0 in
       let sz := al_sz n in
       al_over n = false -> al_classed uo sz = true -> is0 (al_head uo mem sz) = false ->
       forall f, (F < f)%nat ->
       exists tr s',
         run uo bo O f ta (mkC loc stk mem glo ev) = (tr, ORet s')
         /\ (forall q y, In (q, y) tr -> ~ In q (wild ta))
         /\ cstk s' = [al_head uo mem sz] /\ cmem s' = al_pop_mem uo mem n sz
         /\ cglo s' = glo /\ cev s' = ev.
Proof.
  intros wasm al H. unfold alloc_shape in H.
  destruct (tab (module_trees wasm) al) as [t|] eqn:Et; [| discriminate H].
  destruct (alloc_base t) as [T0|] eqn:Eb; [| discriminate H].
  destruct (same_upto_inj wasm T0 al H) as (_ & rho & Er & Hinj). rewrite Et in Er.
  destruct (alloc_base_parts t T0 Eb)
    as (p1 & q1 & m1 & x1 & np1 & nr1 & r1 & p2 & q2 & m2 & x2 & np2 & nr2 & r2 & p3 & q3 & m3 & x3 & np3 & nr3 & r3
        & gl & ET & H1 & H2 & H3).
  exists (repos rho T0), (wts T0). split; [exact Er |].
  intros uo bo O loc stk mem glo ev n sz Hov Hcl Hh f Hf.
  subst T0.
  destruct (alloc_pop_runs uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3
              gl loc stk mem glo ev H1 H2 H3 Hov Hcl Hh f Hf) as (tr & s' & Hrun & Tm & Props).
  exists (map (rl rho) tr), s'. split; [rewrite run_repos; rewrite Hrun; reflexivity |].
  split; [| exact Props].
  exact (tame_repos rho _ tr Hinj (fun q y Hq => trace_poss uo bo O f _ _ tr _ Hrun q y Hq) Tm).
Qed.

Print Assumptions alloc_shape_pop.

(* The quiet run, shown to be there: the block at a class's list head. *)
Lemma pop_quiet : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo mem (glo : Z -> Z) n,
    let sz := al_sz n in
    al_over n = false -> al_classed uo sz = true -> is0 (al_head uo mem sz) = false ->
    quiet_alloc uo bo ta mem glo n (al_head uo mem sz).
Proof.
  intros wasm al Ea.
  destruct (alloc_shape_pop wasm al Ea) as (ta & Fa & Ta & Hpop).
  exists ta. split; [exact Ta |].
  intros uo bo mem glo n sz Hov Hcl Hh.
  set (O1 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_a := fun i : Z => if i =? 0 then n else 0).
  destruct (Hpop uo bo O1 loc_a [] mem glo 0%nat Hov Hcl Hh (S Fa) ltac:(lia))
    as (tra & sa & Ra & Tma & Sa & _).
  exists O1, (S Fa), (mkC loc_a [] mem glo 0%nat), tra, (ORet sa), sa, [].
  split; [exact Ra |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
  split; [exact Tma |]. split; [reflexivity | exact Sa].
Qed.

Print Assumptions pop_quiet.

(* ══ THE FIVE ROUTINES ON THIS PATH ════════════════════════════════════ *)

Theorem msets_heap_pop : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl, clz_means uo ->
  forall t mem c (rk : Z -> nat) loc glo ev,
    let n := ms_size mem t in
    let sz := al_sz n in
    let r := al_head uo mem sz in
    tab_ok c t mem -> ms_cap mem t = c -> 1 <= c -> arr_fits c t ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    loc 0 = t -> ms_room mem t = false ->
    al_over n = false -> al_classed uo sz = true -> is0 r = false ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word mem (u32 t + 8) <= 65520 ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ tab_room (c + 1) r (cmem s') /\ ms_cap (cmem s') r = 2 * c
      /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
            ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm.
  destruct (msets_heap_full_put wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta & Ta & Put).
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { unfold msets_heap in H. apply in_map_iff in H.
    destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
    injection E as -> -> -> -> -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [_ E2].
    unfold heap_parts in E2. apply andb_true_iff in E2. exact (proj1 E2). }
  destruct (pop_quiet wasm al Ea) as (ta' & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  intros uo bo tbl Hclz t mem c rk loc glo ev n sz r HT Ecap C1 Ft Hrk Ht Hroom Hov Hcl Hh.
  exact (Put uo bo tbl Hclz t mem c rk loc glo ev r HT Ecap C1 Ft Hrk Ht Hroom (Hq uo bo mem glo n Hov Hcl Hh)).
Qed.

Theorem mnews_heap_pop : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  forall uo bo tbl loc mem (glo : Z -> Z) ev,
    let cap := loc 0 in
    let n := mn_size cap in
    let sz := al_sz n in
    let r := al_head uo mem sz in
    al_over n = false -> al_classed uo sz = true -> is0 r = false ->
    1 <= u32 cap -> arr_fits (u32 cap) r ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S ev
      /\ tab_room 0 r (cmem s') /\ ms_cap (cmem s') r = u32 cap
      /\ (forall a, ~ inblock (u32 cap) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
            cmem s' a = mem a).
Proof.
  intros wasm cs f al H.
  destruct (mnews_heap_runs wasm cs f al H) as (ta & Ta & Runs).
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { unfold mnews_heap in H. apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
    apply andb_true_iff in E. exact (proj2 E). }
  destruct (pop_quiet wasm al Ea) as (ta' & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  intros uo bo tbl loc mem glo ev cap n sz r Hov Hcl Hh.
  exact (Runs uo bo tbl loc mem glo ev r (Hq uo bo mem glo n Hov Hcl Hh)).
Qed.

Theorem push8s_heap_pop : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  forall uo bo tbl, clz_means uo ->
  forall loc mem (glo : Z -> Z) ev,
    let l := loc 0 in
    let v := loc 1 in
    let len := p8_len mem l in
    let n := p8_newcap mem l in
    let sz := al_sz n in
    let r := al_head uo mem sz in
    p8_full mem l = true ->
    al_over n = false -> al_classed uo sz = true -> is0 r = false ->
    u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    p8_cap mem l <= 65520 -> dc_none mem l = false ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 l + 12 + i))
      /\ (forall j, 0 <= j < 8 -> mbyte (cmem s') (u32 r + 12 + u32 len + j) = (v / 256 ^ j) mod 256)
      /\ word (cmem s') (u32 r + 4) = (u32 len + 8) mod M32
      /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len + 8) -> ~ (u32 l <= a < u32 l + 4) ->
            ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs f al cp dc H.
  destruct (push8s_heap_pushed wasm cs f al cp dc H) as (ta & Ta & Push).
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { unfold push8s_heap in H. apply in_map_iff in H. destruct H as ([[[f' al'] cp'] dc'] & E & _).
    injection E as -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (pop_quiet wasm al Ea) as (ta' & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  intros uo bo tbl Hclz loc mem glo ev l v len n sz r Hfull Hov Hcl Hh.
  exact (Push uo bo tbl Hclz loc mem glo ev r Hfull (Hq uo bo mem glo n Hov Hcl Hh)).
Qed.

Theorem resvs_heap_pop : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  forall uo bo tbl, clz_means uo ->
  forall loc mem (glo : Z -> Z) ev,
    let l := loc 0 in
    let n := loc 1 in
    let len := rv_len mem l in
    let m := rv_newcap mem l n in
    let sz := al_sz m in
    let r := al_head uo mem sz in
    rv_short mem l n = true ->
    al_over m = false -> al_classed uo sz = true -> is0 r = false ->
    u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    rv_cap mem l <= 65520 -> rv_shared mem l = false -> dc_none mem l = false ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 l + 12 + i))
      /\ word (cmem s') (u32 r + 4) = u32 len
      /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len) -> ~ (u32 l <= a < u32 l + 4) ->
            ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs f al cp ex dc g H.
  destruct (resvs_heap_roomed wasm cs f al cp ex dc g H) as (ta & Ta & Room).
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { unfold resvs_heap in H. apply in_map_iff in H.
    destruct H as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
    injection E as -> -> -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (pop_quiet wasm al Ea) as (ta' & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  intros uo bo tbl Hclz loc mem glo ev l n len m sz r Hshort Hov Hcl Hh.
  exact (Room uo bo tbl Hclz loc mem glo ev r Hshort (Hq uo bo mem glo m Hov Hcl Hh)).
Qed.

Theorem concats_heap_pop : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  forall uo bo tbl loc mem (glo : Z -> Z) ev,
    let a := u32 (loc 0) in
    let b := u32 (loc 1) in
    let la := u32 (len_a loc mem) in
    let lb := u32 (len_b loc mem) in
    let n := asked loc mem in
    let sz := al_sz n in
    let r0 := al_head uo mem sz in
    let r := u32 r0 in
    al_over n = false -> al_classed uo sz = true -> is0 r0 = false ->
    a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 -> 100 <= a -> 100 <= b ->
    (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r) ->
    (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r) ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r0]
      /\ (forall i, 0 <= i < la -> mbyte (cmem s') (r + 12 + i) = mbyte mem (a + 12 + i))
      /\ (forall i, 0 <= i < lb -> mbyte (cmem s') (r + 12 + la + i) = mbyte mem (b + 12 + i))
      /\ (forall y, ~ (r <= y < r + 12 + la + lb) -> ~ (48 <= y < 100) -> cmem s' y = mem y).
Proof.
  intros wasm fs f c H.
  destruct (concats_heap_made wasm fs f c H) as (ta & Ta & Made).
  assert (Ea : alloc_shape (module_trees wasm) c = true).
  { unfold concats_heap in H. apply in_map_iff in H. destruct H as ([f' c'] & E & _).
    cbn [fst snd] in E. injection E as -> -> E. apply andb_true_iff in E. exact (proj2 E). }
  destruct (pop_quiet wasm c Ea) as (ta' & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  intros uo bo tbl loc mem glo ev a b la lb n sz r0 r Hov Hcl Hh.
  exact (Made uo bo tbl loc mem glo ev r0 (Hq uo bo mem glo n Hov Hcl Hh)).
Qed.

Print Assumptions msets_heap_pop.
Print Assumptions mnews_heap_pop.
Print Assumptions push8s_heap_pop.
Print Assumptions resvs_heap_pop.
Print Assumptions concats_heap_pop.
