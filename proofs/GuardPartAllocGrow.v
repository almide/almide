(* Almide trust spine — the allocator takes a block from the frontier AND
   GROWS MEMORY for it: there is such a run, and what it ends in.

   GuardPartAllocRuns.v follows the path that takes a block of a size class
   from the heap's frontier when memory's size, as the run is told it,
   reaches the block's end. When it does not, the tree asks the size of
   memory four times more, grows memory by the pages wanted (or as many as
   memory has, when that is more), and goes on to write the header -- unless
   the growing answered a negative number, when it leaves by its third
   exit. In the reference run the growing of memory may leave any memory
   (GuardWasmRef.v: "memory may change"). So this path is followed under a
   premise on the table of answers, at the one place the tree grows memory:

     al_failed g          the growing's answer `g` is negative (as a signed
                          32-bit number): the tree's test for its third exit.
     alloc_grow_evals     when the size does not wrap, has a class, the
                          class's list is empty, the block does not wrap,
                          memory's size as the run is told it does NOT reach
                          the block's end, the growing's answer is not
                          negative AND THE MEMORY THE RUN IS HANDED BACK
                          FROM THE GROWING IS THE MEMORY IT HAD: `evals` of
                          `alloc_tree` ends at the tree's end exactly as the
                          path that does not grow -- the frontier on the
                          stack, the three header words written there, the
                          frontier's global the block's end -- six answers
                          taken (five sizes of memory and the growing's).
     alloc_grow_runs      so with more fuel than the tree has instructions
                          the RUN of the tree is that, and it comes to no
                          call when the exits' own bytes lie at 477 or above.
     calls_repos          a tree's calls, its start bytes replaced.
     alloc_shape_grow     of a module's function `alloc_shape` answers `true`
                          for: its own tree has such a run.

   The premise is of the environment, as `clz_means` is: in WebAssembly a
   `memory.grow` that does not fail leaves every byte that was there as it
   was and adds zero pages after them. Nothing here shows it; the reference
   run does not model it.

   NOT SAID: that memory after the growing reaches the block's end (the tree
   does not ask again, and the reference run has no size of memory); the
   path on which the growing fails (the third exit: no state at the end);
   the large list's path. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartAllocGl GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap
  GuardPartMNewHeap GuardPartPutFullRuns.
Import ListNotations.
Open Scope Z_scope.

(* The growing of memory answered a negative number. *)
Definition al_failed (g : Z) : bool := s32 g <? s32 0.

(* The events of a trace all stand below byte 477 and not at the loop's. *)
Definition calm_g (tr : trace) : bool :=
  forallb (fun e => (fst e <? 477)%nat && negb (Nat.eqb (fst e) 151)) tr.

Lemma calm_g_at : forall tr q y, calm_g tr = true -> In (q, y) tr -> (q < 477)%nat /\ q <> 151%nat.
Proof.
  intros tr q y Hc Hin. unfold calm_g in Hc. rewrite forallb_forall in Hc. specialize (Hc (q, y) Hin).
  cbn [fst] in Hc. apply andb_true_iff in Hc. destruct Hc as [H1 H2].
  apply Nat.ltb_lt in H1. apply negb_true_iff in H2. apply Nat.eqb_neq in H2. split; assumption.
Qed.

Section Grow.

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
    al_round al_over al_tiny al_cls al_classed al_slot al_head al_blk al_big al_end al_wrap al_short al_failed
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

Ltac al_empty h H :=
  let h' := al_nf h in
  let E := fresh "E" in
  destruct (is0 h') eqn:E;
  [ | exfalso; assert (X : is0 h = false) by exact E; rewrite H in X; change (is0 0) with true in X;
      discriminate X ];
  al_norm.

Theorem alloc_grow_evals :
  forall p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev,
  let n := loc 0 in
  let sz := al_sz n in
  let p := glo gl in
  al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
  al_wrap uo p sz = false -> al_short uo (oval O ev 0%nat) p sz = true ->
  al_failed (oval O (S (S (S (S (S ev))))) 0%nat) = false -> omem O (S (S (S (S (S ev))))) = mem ->
  exists tr s',
    evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                              (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
          (mkC loc stk mem glo ev) = (tr, ONext s')
    /\ calm_g tr = true
    /\ cstk s' = p :: stk /\ cmem s' = al_mem uo mem p n sz
    /\ cglo s' = upd_loc glo gl (al_end uo p sz) /\ cev s' = S (S (S (S (S (S ev))))).
Proof.
  intros p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev
         n sz p Hov Hcl Hh Hwr Hsh Hok Hkeep.
  pose proof (classed_small uo sz Hcl) as Hbig.
  destruct (al_tiny n) eqn:Et.
  - assert (Esz : sz = 16) by (unfold sz, al_sz; rewrite Et; reflexivity).
    clearbody sz. subst sz. subst n p.
    set (P := fun (tr : trace) (s' : cst) =>
                calm_g tr = true
                /\ cstk s' = glo gl :: stk /\ cmem s' = al_mem uo mem (glo gl) (loc 0) 16
                /\ cglo s' = upd_loc glo gl (al_end uo (glo gl) 16) /\ cev s' = S (S (S (S (S (S ev)))))).
    change (exists tr s',
              evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                        (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
                    (mkC loc stk mem glo ev) = (tr, ONext s') /\ P tr s').
    al_norm.
    al_pick (al_over (loc 0)) Hov.
    al_pick (al_tiny (loc 0)) Et.
    al_pick (al_classed uo 16) Hcl.
    al_empty (al_head uo mem 16) Hh.
    al_pick (al_big uo 16) Hbig.
    al_pick (al_wrap uo (glo gl) 16) Hwr.
    al_pick (al_short uo (oval O ev 0%nat) (glo gl) 16) Hsh.
    al_pick (al_failed (oval O (S (S (S (S (S ev))))) 0%nat)) Hok.
    eexists. eexists. split; [reflexivity |].
    unfold P. cbn [cstk cmem cglo cev]. rewrite Hkeep. repeat split; reflexivity.
  - assert (Esz : sz = al_round n) by (unfold sz, al_sz; rewrite Et; reflexivity).
    clearbody sz. subst sz. subst n p.
    set (P := fun (tr : trace) (s' : cst) =>
                calm_g tr = true
                /\ cstk s' = glo gl :: stk /\ cmem s' = al_mem uo mem (glo gl) (loc 0) (al_round (loc 0))
                /\ cglo s' = upd_loc glo gl (al_end uo (glo gl) (al_round (loc 0)))
                /\ cev s' = S (S (S (S (S (S ev)))))).
    change (exists tr s',
              evals uo bo O (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                        (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
                    (mkC loc stk mem glo ev) = (tr, ONext s') /\ P tr s').
    al_norm.
    al_pick (al_over (loc 0)) Hov.
    al_pick (al_tiny (loc 0)) Et.
    al_pick (al_classed uo (al_round (loc 0))) Hcl.
    al_empty (al_head uo mem (al_round (loc 0))) Hh.
    al_pick (al_big uo (al_round (loc 0))) Hbig.
    al_pick (al_wrap uo (glo gl) (al_round (loc 0))) Hwr.
    al_pick (al_short uo (oval O ev 0%nat) (glo gl) (al_round (loc 0))) Hsh.
    al_pick (al_failed (oval O (S (S (S (S (S ev))))) 0%nat)) Hok.
    eexists. eexists. split; [reflexivity |].
    unfold P. cbn [cstk cmem cglo cev]. rewrite Hkeep. repeat split; reflexivity.
Qed.

End Grow.

Print Assumptions alloc_grow_evals.

(* ══ THE RUN ═══════════════════════════════════════════════════════════ *)

Lemma loops_alloc_tree : forall X1 X2 X3 gl q,
  In q (loops (alloc_tree X1 X2 X3 gl)) ->
  q = 151%nat \/ In q (loops X1) \/ In q (loops X2) \/ In q (loops X3).
Proof.
  intros X1 X2 X3 gl q H. unfold alloc_tree in H. cbn [loops loops1 app] in H.
  repeat (rewrite in_app_iff in H || cbn [In] in H).
  intuition (subst; auto).
Qed.

Lemma calls_alloc_tree : forall X1 X2 X3 gl c,
  In c (calls (alloc_tree X1 X2 X3 gl)) -> In c (calls X1) \/ In c (calls X2) \/ In c (calls X3).
Proof.
  intros X1 X2 X3 gl c H. unfold calls, alloc_tree in H. cbn [flat_map calls1 app] in H.
  repeat (rewrite in_app_iff in H || cbn [In] in H).
  unfold calls. intuition auto.
Qed.

Theorem alloc_grow_runs :
  forall uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev,
  high (exit_of p1 q1 m1 x1 np1 nr1 r1) -> high (exit_of p2 q2 m2 x2 np2 nr2 r2) ->
  high (exit_of p3 q3 m3 x3 np3 nr3 r3) ->
  let n := loc 0 in
  let sz := al_sz n in
  let p := glo gl in
  al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
  al_wrap uo p sz = false -> al_short uo (oval O ev 0%nat) p sz = true ->
  al_failed (oval O (S (S (S (S (S ev))))) 0%nat) = false -> omem O (S (S (S (S (S ev))))) = mem ->
  forall f,
    (wts (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                     (exit_of p3 q3 m3 x3 np3 nr3 r3) gl) < f)%nat ->
    exists tr s',
      run uo bo O f (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)
          (mkC loc stk mem glo ev) = (tr, ONext s')
      /\ (forall q x np nr y,
            In (q, x, np, nr) (calls (alloc_tree (exit_of p1 q1 m1 x1 np1 nr1 r1) (exit_of p2 q2 m2 x2 np2 nr2 r2)
                                                 (exit_of p3 q3 m3 x3 np3 nr3 r3) gl)) -> ~ In (q, y) tr)
      /\ cstk s' = p :: stk /\ cmem s' = al_mem uo mem p n sz
      /\ cglo s' = upd_loc glo gl (al_end uo p sz) /\ cev s' = S (S (S (S (S (S ev))))).
Proof.
  intros uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3 gl loc stk mem glo ev
         H1 H2 H3 n sz p Hov Hcl Hh Hwr Hsh Hok Hkeep f Hf.
  destruct (alloc_grow_evals uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3
              gl loc stk mem glo ev Hov Hcl Hh Hwr Hsh Hok Hkeep) as (tr & s' & E & Hc & Props).
  exists tr, s'. split; [| split; [| exact Props]].
  - apply evals_run_tame; [exact Hf | exact E |].
    intros q y Hq Hl. destruct (calm_g_at tr q y Hc Hq) as [Hlt Hne].
    destruct (loops_alloc_tree _ _ _ gl q Hl) as [E1 | [L | [L | L]]]; [contradiction | | |];
      apply loops_wild in L; [pose proof (H1 q L) | pose proof (H2 q L) | pose proof (H3 q L)]; lia.
  - intros q x np nr y Hcq Hy. destruct (calm_g_at tr q y Hc Hy) as [Hlt Hne].
    destruct (calls_alloc_tree _ _ _ gl _ Hcq) as [C | [C | C]];
      apply calls_wild in C; [pose proof (H1 q C) | pose proof (H2 q C) | pose proof (H3 q C)]; lia.
Qed.

Print Assumptions alloc_grow_runs.

(* ══ OF A MODULE'S OWN ALLOCATOR ═══════════════════════════════════════ *)

Lemma calls_repos_all : forall rho b,
  Forall (fun n => calls1 (repos1 rho n) = map (rc rho) (calls1 n)) b ->
  flat_map calls1 (map (repos1 rho) b) = map (rc rho) (flat_map calls1 b).
Proof.
  intros rho b H. induction H as [|n r Hn _ IH]; [reflexivity |].
  cbn [map flat_map]. rewrite Hn, IH, map_app. reflexivity.
Qed.

Lemma calls1_repos : forall rho n, calls1 (repos1 rho n) = map (rc rho) (calls1 n).
Proof.
  intros rho. apply each_node.
  - intros p res body H. cbn [repos1 calls1]. exact (calls_repos_all rho body H).
  - intros p res body H. cbn [repos1 calls1]. exact (calls_repos_all rho body H).
  - intros p res he thn els Ht He. cbn [repos1 calls1].
    rewrite map_app, (calls_repos_all rho thn Ht), (calls_repos_all rho els He). reflexivity.
  - intros n. destruct n; try exact I; reflexivity.
Qed.

Theorem calls_repos : forall rho ns, calls (repos rho ns) = map (rc rho) (calls ns).
Proof.
  intros rho ns. unfold calls, repos. apply calls_repos_all. apply Forall_forall. intros n _.
  exact (calls1_repos rho n).
Qed.

Theorem alloc_shape_grow : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl F,
    tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl
    /\ forall uo bo O loc stk mem glo ev,
       let n := loc 0 in
       let sz := al_sz n in
       let p := glo gl in
       al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
       al_wrap uo p sz = false -> al_short uo (oval O ev 0%nat) p sz = true ->
       al_failed (oval O (S (S (S (S (S ev))))) 0%nat) = false -> omem O (S (S (S (S (S ev))))) = mem ->
       forall f, (F < f)%nat ->
       exists tr s',
         run uo bo O f ta (mkC loc stk mem glo ev) = (tr, ONext s')
         /\ (forall q x np nr y, In (q, x, np, nr) (calls ta) -> ~ In (q, y) tr)
         /\ cstk s' = p :: stk /\ cmem s' = al_mem uo mem p n sz
         /\ cglo s' = upd_loc glo gl (al_end uo p sz) /\ cev s' = S (S (S (S (S (S ev))))).
Proof.
  intros wasm al H. unfold alloc_shape in H.
  destruct (tab (module_trees wasm) al) as [t|] eqn:Et; [| discriminate H].
  destruct (alloc_base t) as [T0|] eqn:Eb; [| discriminate H].
  destruct (same_upto_inj wasm T0 al H) as (_ & rho & Er & Hinj). rewrite Et in Er.
  destruct (alloc_base_parts_gl t T0 Eb)
    as (p1 & q1 & m1 & x1 & np1 & nr1 & r1 & p2 & q2 & m2 & x2 & np2 & nr2 & r2 & p3 & q3 & m3 & x3 & np3 & nr3 & r3
        & gl & ET & H1 & H2 & H3 & Eg).
  exists (repos rho T0), gl, (wts T0). split; [exact Er |].
  split; [injection Er as <-; exact Eg |].
  intros uo bo O loc stk mem glo ev n sz p Hov Hcl Hh Hwr Hsh Hok Hkeep f Hf.
  subst T0.
  destruct (alloc_grow_runs uo bo O p1 q1 m1 x1 np1 nr1 r1 p2 q2 m2 x2 np2 nr2 r2 p3 q3 m3 x3 np3 nr3 r3
              gl loc stk mem glo ev H1 H2 H3 Hov Hcl Hh Hwr Hsh Hok Hkeep f Hf) as (tr & s' & Hrun & Nc & Props).
  exists (map (rl rho) tr), s'. split; [rewrite run_repos; rewrite Hrun; reflexivity |].
  split; [| exact Props].
  intros q x np nr y Hcq Hy. rewrite calls_repos in Hcq. apply in_map_iff in Hcq.
  destruct Hcq as ([[[q0 x0] np0] nr0] & E & Hc0). cbn [rc] in E. injection E as E1 E2 E3 E4. subst x0 np0 nr0.
  apply in_map_iff in Hy. destruct Hy as ([q1' y1] & E & Hy1). unfold rl in E. cbn [fst snd] in E.
  injection E as E5 E6. subst y1.
  assert (Eq : q1' = q0).
  { apply Hinj; [exact (trace_poss uo bo O f _ _ tr _ Hrun q1' y Hy1)
                | apply wild_poss; exact (calls_wild _ q0 x np nr Hc0) | congruence]. }
  subst q1'. exact (Nc q0 x np nr y Hc0 Hy1).
Qed.

Print Assumptions calls_repos.
Print Assumptions alloc_shape_grow.
