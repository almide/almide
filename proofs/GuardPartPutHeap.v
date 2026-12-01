(* Almide trust spine — the put into a FULL keyed table, its calls of the
   allocator and of the free routine followed into their own runs.

   GuardPartTabRoom.v's `mset_room` says where a put that grows writes under
   two premises about memory: the allocator's call leaves the old table's
   bytes as they were, and the call that gives the old table up leaves the
   new table's. Here those two are not premises. The allocator's call is a
   run of the allocator's own tree and GuardAllocRun.v's `alloc_writes` says
   where such a run writes (the header of the block it returns and the list
   heads at 48..99); the call that gives the old table up is a run of the
   free routine's tree and GuardFreeRun.v's `free_writes` says where that
   writes (the block's first payload word and the list heads). What is left
   as a premise is about WHERE the block the allocator answered lies -- in
   the address space, at 100 or above, apart from the old table -- not about
   what the two routines do to memory.

     mset_glo         the globals at the put's call of the allocator are
                      those it was entered with.
     mset_grow_heap   the put, from an empty stack, on a full table with
                      `tab_room c`, in an execution that follows its three
                      calls, when
                        - the allocator's tree is one `alloc_writes` holds of
                          (proved of each module's own tree by
                          GuardAllocRun.v's script), and a run of it from the
                          memory, the globals and the size of this call comes
                          to no call, no growing of memory and no loop (the
                          runs `alloc_writes` speaks of);
                        - the function called to give the old table up has
                          the free routine's tree, `i32.clz` means the count
                          of leading zeros, and the old table's capacity word
                          is at most 65520 (then GuardFreeRun.v's
                          `free_small_block`: its run takes no large-list
                          path);
                        - the block answered, `r`, lies in the address space
                          for twice the room, both blocks lie at 100 or
                          above, and the new block lies wholly below the old
                          table's address or wholly above the old table's
                          block:
                      ends with `tab_room (c + 1) r`, `r` returned, the room
                      twice what it was, and NO BYTE WRITTEN but the new
                      table's block, the twelve bytes of the new block's
                      header, the old table's first payload word and the
                      list heads at 48..99.
     msets_whole_grow_heap
                      of a module's function `msets_whole` answers `true`
                      for.
     msets_heap wasm cs
                      ONE LIST the kernel computes, per candidate (the put,
                      the allocator, the function that gives a block up, the
                      insert routine and its four): `true` when `msets_whole`
                      answers `true` for the candidate AND
                      GuardPartAllocTree.v's `heap_parts` answers `true` for
                      its allocator and its release -- the allocator's body
                      is the allocator's tree (up to four things read off it
                      and the bytes its instructions start at), the
                      release's is the free routine's.
     msets_heap_grow  `mset_grow_heap` from one row `true` of that list:
                      nothing is asked of the allocator's tree but what the
                      kernel checked.

   NOT SAID: that the allocator answers a block that lies so (that it is
   apart from every live block is the heap's invariant, of which nothing is
   proved on the reference run); that its run is one of the runs
   `alloc_writes` speaks of (a table of more than the size classes takes the
   large list, a loop: of that run nothing is said); that there is such an
   execution (the allocator's and the free routine's runs are not shown to
   be there); that the old table's capacity word is what the allocator wrote
   there. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns GuardPartInsState
  GuardPartPutSame GuardPartInsStr GuardPartAllocTree.
Import ListNotations.
Open Scope Z_scope.

Lemma mcopy_out : forall m d s n x, ~ (d <= x < d + n) -> mcopy m d s n x = m x.
Proof.
  intros m d s n x H. unfold mcopy.
  destruct (Z.leb_spec d x) as [H1 | H1]; destruct (Z.ltb_spec x (d + n)) as [H2 | H2];
    cbn [andb]; try reflexivity. exfalso. apply H. lia.
Qed.

(* ── the globals at the call of the allocator ── *)

Section Glo.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac ms_norm :=
  cbv beta iota zeta delta [evals eval1 mset_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mset_post ms_tail ms_count ms_cap ms_room ms_size ms_copied ms_grown ms_key add32 sub32 mul32 shl32 word].

Ltac ms_nf c :=
  eval cbv beta iota zeta delta [evals eval1 mset_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    mset_post ms_tail ms_count ms_cap ms_room ms_size ms_copied ms_grown ms_key add32 sub32 mul32 shl32 word] in c.

Lemma mset_glo : forall al dc ins f s tr o,
  run uo bo O f (mset_tree al dc ins) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  ms_room (cmem s) (cloc s 0) = false -> map cglo (calls_at tr 34) = [cglo s].
Proof.
  intros al dc ins f [loc stk mem glo ev] tr o E Hs Ho Hroom. cbn [cstk] in Hs. subst stk.
  cbn [cmem cloc cglo] in *.
  pose proof (run_evals uo bo O f (mset_tree al dc ins) _ tr o
                (eq_refl : loopfree (mset_tree al dc ins) = true) E Ho) as Ev.
  clear E Ho. revert Ev. ms_norm.
  let c' := ms_nf (ms_room mem (loc 0)) in
  match goal with
  | |- context [is0 (if c' then 0 else 1)] => destruct c' eqn:Hc'
  end;
  [change (is0 0) with true | change (is0 1) with false]; ms_norm.
  - intros _. exfalso.
    assert (X : ms_room mem (loc 0) = true) by exact Hc'. rewrite X in Hroom. discriminate Hroom.
  - intros Ev. apply pair_equal_spec in Ev. destruct Ev as [<- _]. ms_norm. reflexivity.
Qed.

End Glo.

(* ── the put that grows, the three calls followed ── *)

Section Heap.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable f cmp bal ra rb : Z.
Variable tc : list node.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some tc.
Hypothesis Hq : quiet tc = true.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.

(* The allocator: a tree `alloc_writes` holds of. The free routine. *)
Variable al dc : Z.
Variable ta : list node.
Hypothesis Hal : trees al = Some ta.
Hypothesis Hal0 : 0 <= al.
Hypothesis Haw : alloc_writes ta.
Hypothesis Hdc : trees dc = Some free_tree.
Hypothesis Hdc0 : 0 <= dc.
Hypothesis Hclz : clz_means uo.

Theorem mset_grow_heap : forall rhom fm d Or fuel s tr o,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  forall c, tab_room c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
  ms_room (cmem s) (cloc s 0) = false ->
  let t := cloc s 0 in
  let r := oval Or (cev s) 0%nat in
  (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
     cloc s0 0 = ms_size (cmem s) t -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
  arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
  (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
  word (cmem s) (u32 t + 8) <= 65520 ->
  tab_room (c + 1) r (cmem s') /\ cstk s' = [r] /\ ms_cap (cmem s') r = 2 * c
  /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
        ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof using Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0 Hal Hal0 Haw Hdc Hdc0 Hclz.
  intros rhom fm d Or fuel s tr1 o Hm He Hs s' Hs' c TR HB Hroom t r Htame HBr Hr100 Ht100 Hdis Hcap.
  (* what GuardPartTabRoom.v says, its two premises about memory still to show *)
  pose proof (mset_room uo bo trees tbl f cmp bal ra rb tc rhof rhob Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0
                rhom fm al dc d Or fuel s tr1 o Hm He Hs s' Hs' c TR HB) as R.
  rewrite Hroom in R. destruct R as (Ecap & R). fold t r in Ecap, R.
  pose proof TR as TR0. destruct TR0 as ((Ec & _ & _) & _ & _). fold t in Ec.
  pose proof (word_range (cmem s) (u32 t + 28)) as Rc. rewrite Ec in Rc.
  pose proof (u32_range t) as Bt. pose proof (u32_range r) as Br.
  pose proof HB as HB'. unfold arr_fits in HB'. fold t in HB'. rewrite Ecap in HB'.
  pose proof HBr as HBr'. unfold arr_fits in HBr'.
  (* the routine's own run, and its calls *)
  destruct (exec_r_repos uo bo trees tbl rhom (mset_tree al dc f) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & Hcalls).
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (mset_ends uo bo Or al dc f fuel s tr o Hrun Hs s' Hs') as P.
  unfold mset_post in P. cbv zeta in P. rewrite Hroom in P. fold t r in P.
  destruct P as (S1 & M1 & E1 & S2 & M2 & E2 & _).
  pose proof (mset_glo uo bo Or al dc f fuel s tr o Hrun Hs Ho Hroom) as G1.
  (* the allocator's call: its own run, tame; where it writes *)
  assert (HA : forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> omem Or (cev s) z = cmem s z).
  { destruct (calls_at_one tr 34 _ _ _ _ S1 M1 G1 E1) as (y1 & I1 & Y1s & Y1m & Y1g & Y1e).
    destruct (Hcalls 34%nat al 1%nat 1%nat y1 ltac:(rewrite mset_calls; cbn [In]; tauto) I1) as [_ [H | [H | H]]];
      [| destruct H as (Hneg & _); lia | destruct H as (_ & Hn & _); rewrite Hal in Hn; discriminate Hn].
    destruct H as (_ & O' & fuel' & s0 & tr0 & o0 & sf & He0 & (Em & Eg & El) & Hsf & (Bm & _ & Bv)).
    destruct d as [| d']; [destruct He0 |].
    cbn [exec_r] in He0. destruct He0 as (tree & Ht & Hrun0 & _). rewrite Hal in Ht. injection Ht as <-.
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Y1s in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0.
    pose proof (Htame O' fuel' s0 tr0 o0 Hrun0 ltac:(rewrite Em; exact Y1m) ltac:(rewrite Eg; exact Y1g) L0) as Tm.
    destruct (Haw uo bo O' fuel' s0 tr0 o0 Hrun0 Tm sf Hsf) as (r' & rest & Sst & Fr).
    destruct (Bv eq_refl) as (rest' & Bs). rewrite Sst in Bs. injection Bs as Er _.
    rewrite Y1e in Bm, Er. fold r in Er. subst r'.
    intros z Hz1 Hz2. rewrite Bm. rewrite (Fr z Hz1 Hz2). rewrite Em. rewrite Y1m. reflexivity. }
  (* the memory the old table is given up in, outside the new block *)
  set (G := ms_grown (omem Or (cev s)) (cmem s) t r) in *.
  assert (E12 : u32 (add32 r 12) = u32 r + 12) by (apply add32_small; lia).
  assert (Ecp : u32 (ms_copied (cmem s) t) = 24 + 16 * (c + 1)).
  { unfold ms_copied. rewrite Ecap.
    assert (Uc : u32 c = c) by (unfold u32; apply Z.mod_small; lia).
    rewrite size_is; rewrite Uc; lia. }
  assert (HG : forall x, ~ (u32 r + 12 <= x < u32 r + 36 + 16 * (c + 1)) -> ~ (48 <= x < 100) ->
                 ~ (u32 r <= x < u32 r + 12) -> G x = cmem s x).
  { intros x Hx H1 H2. unfold G, ms_grown.
    rewrite stored_out by lia. rewrite mcopy_out by (rewrite E12, Ecp; lia). exact (HA x H1 H2). }
  (* the call that gives the old table up: the free routine's own run, small; where it writes *)
  assert (HM : forall z, ~ (u32 t + 12 <= z < u32 t + 16) -> ~ (48 <= z < 100) -> omem Or (S (cev s)) z = G z).
  { destruct (calls_at_one3 tr 75 _ _ _ S2 M2 E2) as (y2 & I2 & Y2s & Y2m & Y2e).
    destruct (Hcalls 75%nat dc 1%nat 0%nat y2 ltac:(rewrite mset_calls; cbn [In]; tauto) I2) as [_ [H | [H | H]]];
      [| destruct H as (Hneg & _); lia | destruct H as (_ & Hn & _); rewrite Hdc in Hn; discriminate Hn].
    destruct H as (_ & O' & fuel' & s0 & tr0 & o0 & sf & He0 & (Em & _ & El) & Hsf & (Bm & _ & _)).
    destruct d as [| d']; [destruct He0 |].
    cbn [exec_r] in He0. destruct He0 as (tree & Ht & Hrun0 & _). rewrite Hdc in Ht. injection Ht as <-.
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Y2s in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0.
    assert (Em' : cmem s0 = G) by (rewrite Em; exact Y2m).
    assert (Hsm : forall y, ~ In (free_large, y) tr0).
    { apply (free_small_block uo bo O' fuel' s0 tr0 o0 Hclz); [| exact Hrun0].
      change (word (cmem s0) (u32 (cloc s0 0) + 8) <= 65520). rewrite L0, Em'.
      rewrite (word_ext G (cmem s) (u32 t + 8)); [exact Hcap |].
      intros x Hx. apply HG; lia. }
    intros z Hz1 Hz2.
    destruct (free_writes uo bo O' fuel' s0 tr0 o0 Hrun0 Hsm z ltac:(rewrite L0; exact Hz1) Hz2) as [_ Fz].
    rewrite <- Y2e, Bm. rewrite (Fz sf Hsf). rewrite Em'. reflexivity. }
  (* so the two premises of `mset_room` hold *)
  destruct (R HBr ltac:(intros x Hx; unfold inblock in Hx; apply HA; lia)
              ltac:(intros x Hx; unfold inblock in Hx; apply HM; lia)) as (TR' & Sst & Ecap' & Fr & _).
  split; [exact TR' |]. split; [exact Sst |]. split; [exact Ecap' |].
  intros a Ha H1 H2 H3. rewrite (Fr a Ha). rewrite (HM a H2 H3).
  apply HG; [unfold inblock in Ha; lia | exact H3 | exact H1].
Qed.

End Heap.

Print Assumptions mset_glo.
Print Assumptions mset_grow_heap.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Of a function `msets_whole` answers `true` for, whose allocator has a tree
   `alloc_writes` holds of and whose release is the free routine. *)
Theorem msets_whole_grow_heap : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) ->
  forall ta, tab (module_trees wasm) al = Some ta -> 0 <= al -> alloc_writes ta ->
  tab (module_trees wasm) dc = Some free_tree -> 0 <= dc ->
  forall uo bo tbl, clz_means uo ->
  forall d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    forall c, tab_room c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
    ms_room (cmem s) (cloc s 0) = false ->
    let t := cloc s 0 in
    let r := oval Or (cev s) 0%nat in
    (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
       cloc s0 0 = ms_size (cmem s) t -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word (cmem s) (u32 t + 8) <= 65520 ->
    tab_room (c + 1) r (cmem s') /\ cstk s' = [r] /\ ms_cap (cmem s') r = 2 * c
    /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
          ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H ta Ta Al0 Aw Tf Dc0 uo bo tbl Hclz d Or fuel s tr o He Hs s' Hs'.
  unfold msets_whole in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E6].
  apply andb_true_iff in E. destruct E as [E E5]. apply andb_true_iff in E. destruct E as [E E4].
  apply andb_true_iff in E. destruct E as [E E3]. apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (same_upto_at wasm _ f E1) as (_ & rhom & T1). destruct (same_upto_at wasm _ ins E2) as (I0 & rhof & T2).
  destruct (same_upto_at wasm _ bal E3) as (B0 & rhob & T3).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  destruct (quiet_at wasm cmp E6) as (C0 & tc & T6 & Q).
  exact (mset_grow_heap uo bo (tab (module_trees wasm)) tbl ins cmp bal ra rb tc rhof rhob T2 T3 T4 T5 T6 Q I0 B0 Ra0 Rb0 C0
           al dc ta Ta Al0 Aw Tf Dc0 Hclz rhom f d Or fuel s tr o T1 He Hs s' Hs').
Qed.

Print Assumptions msets_whole_grow_heap.

(* ══ ONE LIST ══════════════════════════════════════════════════════════ *)

Definition msets_heap (wasm : list Z) (cs : list mcand) : list (mcand * bool) :=
  map (fun c => match c with
                | (f, al, dc, ins, cmp, bal, ra, rb) =>
                    (c, one_b (msets_whole wasm [c]) && heap_parts (module_trees wasm) al dc)
                end) cs.

Theorem msets_heap_grow : forall wasm cs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    forall c, tab_room c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
    ms_room (cmem s) (cloc s 0) = false ->
    let t := cloc s 0 in
    let r := oval Or (cev s) 0%nat in
    (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
       cloc s0 0 = ms_size (cmem s) t -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word (cmem s) (u32 t + 8) <= 65520 ->
    tab_room (c + 1) r (cmem s') /\ cstk s' = [r] /\ ms_cap (cmem s') r = 2 * c
    /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
          ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof.
  intros wasm cs f al dc ins cmp bal ra rb H. unfold msets_heap in H.
  apply in_map_iff in H. destruct H as ([[[[[[[f' al'] dc'] ins'] cmp'] bal'] ra'] rb'] & E & _).
  injection E as -> -> -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (heap_parts_at wasm al dc E2) as (A0 & D0 & Td & ta & Ta & Aw).
  assert (Hw : In ((f, al, dc, ins, cmp, bal, ra, rb), true)
                  (msets_whole wasm [(f, al, dc, ins, cmp, bal, ra, rb)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz.
  exact (msets_whole_grow_heap wasm [(f, al, dc, ins, cmp, bal, ra, rb)] f al dc ins cmp bal ra rb Hw
           ta Ta A0 Aw Td D0 uo bo tbl Hclz).
Qed.

Print Assumptions msets_heap_grow.
