(* Almide trust spine — adding to a full list, and making room in one: THERE
   IS an execution that follows the allocator, the copying routine, the
   routine that takes one from the old list's count and the free routine, and
   the list it ends with.

   GuardPartGrowHeap.v says what any execution of the two routines leaves when
   the allocator's answer is the end of a quiet run. Here such executions are
   shown to be there:

     dc_none m l        the old list's count word is 0 (the routine that takes
                        one from it traps);
     dc_last m l        the count word is 1 (the free routine is called).
     dec_runs           the routine that takes one from a block's count
                        (GuardPartDec.v), from any stack, the block below the
                        floor or its count not 0: with more fuel than it has
                        instructions its tree has a run that ends in a state,
                        comes nowhere to the call on its trap, and comes to
                        the call of the free routine just when the block is
                        not below the floor and the count is 1 -- once, on the
                        block, in the memory with the count written.
     dec_exec           so THERE IS an execution of it that follows its call
                        of the free routine (GuardPartFreeRuns.v's run), the
                        block's capacity word at most 65524 and `i32.clz` the
                        count of leading zeros.
     push8_glos, resv_glos
                        the globals at the two routines' calls.
     push8_full_runs    adding an eight-byte value to a full list, from an
                        empty stack, when SOME run of the allocator's tree
                        from the memory and the globals entered, the size the
                        routine asks in its first local, comes to no call, no
                        growing of memory and no loop and ends with `r` on its
                        stack (GuardPartPutFullRuns.v's `quiet_alloc`), the
                        geometry of GuardPartGrowHeap.v's theorem holds of
                        `r`, and the old list's count is not 0: there is an
                        execution that follows all three calls (and the free
                        routine's, two deep) and ends at its end with `r`
                        returned, three answers taken.
     resv_short_runs    the same of making room, the old list's count not
                        more than 1 (above the floor a shared list is the
                        routine's own trap) and not 0.
     dec_shape_inj      GuardPartDec.v's check, with the replacement of start
                        bytes sending different instructions to different
                        bytes.
     bump_quiet         a row `true` of `alloc_shape`: the quiet run IS there
                        when the size has a class whose free list is empty and
                        the class's block from the frontier does not wrap and
                        ends within memory of `msz` pages; it ends with the
                        frontier (GuardPartAllocRuns.v).
     push8s_heap_runs, resvs_heap_runs
                        of a module's function: a row `true` of
                        GuardPartGrowHeap.v's lists.
     push8s_heap_pushed, resvs_heap_roomed
                        ... and THE LIST THAT EXECUTION ENDS WITH: the old
                        one's elements as the memory entered had them (then
                        the value's eight bytes), the length word, and no
                        byte of the memory entered changed but the new
                        block's, the old list's count word and first payload
                        word, and the list heads at 48..99.
     push8s_heap_bump, resvs_heap_bump
                        the same with the allocator's run shown to be there
                        (`bump_quiet`), `r` the frontier.

   NOT SAID: that the block the allocator answers is apart from every live
   block (the geometry is a premise); that the allocator's run off a class's
   list is there; a list below the floor whose count word is 0 or more than 1
   (static data: the path then depends on the floor's global after the
   allocator's run); that the old list, once given up, is not used again. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartPutFullRuns.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE ROUTINE THAT TAKES ONE FROM A BLOCK'S COUNT ════════════════════ *)

Definition dc_left (m : Z -> Z) (l : Z) : Z := sub32 (word m (u32 l + 0)) 1.
Definition dc_none (m : Z -> Z) (l : Z) : bool := u32 (dc_left m l) =? u32 4294967295.
Definition dc_last (m : Z -> Z) (l : Z) : bool := u32 (dc_left m l) =? 0.

Section DecRuns.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

Ltac dc_norm :=
  cbv beta iota zeta delta [evals eval1 dec_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst add32 sub32 mul32 shl32 word].

Ltac dc_nf c :=
  eval cbv beta iota zeta delta [evals eval1 dec_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb outst add32 sub32 mul32 shl32 word
    rv_below dc_left dc_none dc_last] in c.

Ltac dc_pick c E :=
  let c' := dc_nf c in
  match goal with
  | |- context [is0 (if c' then 1 else 0)] => destruct c' eqn:E
  end;
  [change (is0 1) with false | change (is0 0) with true]; dc_norm.

Theorem dec_runs : forall O g ex fr loc stk mem glo ev,
  rv_below glo g (loc 0) = true \/ dc_none mem (loc 0) = false ->
  forall f, (wts (dec_tree g ex fr) < f)%nat ->
  exists tr o s',
    run uo bo O f (dec_tree g ex fr) (mkC loc stk mem glo ev) = (tr, o) /\ outst o s'
    /\ calls_at tr 28 = []
    /\ (if rv_below glo g (loc 0) then calls_at tr 46 = []
        else if dc_last mem (loc 0) then
          map cstk (calls_at tr 46) = [[loc 0]] /\ map cmem (calls_at tr 46) = [dec_mem mem (loc 0)]
          /\ map cev (calls_at tr 46) = [ev] /\ map cglo (calls_at tr 46) = [glo]
        else calls_at tr 46 = []).
Proof.
  intros O g ex fr loc stk mem glo ev Hlive f Hf.
  rewrite (evals_run uo bo O f (dec_tree g ex fr) _ (eq_refl : loopfree (dec_tree g ex fr) = true) Hf).
  dc_norm.
  dc_pick (rv_below glo g (loc 0)) E1.
  - assert (X1 : rv_below glo g (loc 0) = true) by exact E1.
    eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
    rewrite X1. split; reflexivity.
  - assert (X1 : rv_below glo g (loc 0) = false) by exact E1.
    dc_pick (dc_none mem (loc 0)) E2.
    + exfalso. assert (X2 : dc_none mem (loc 0) = true) by exact E2.
      destruct Hlive as [H | H]; [rewrite X1 in H | rewrite X2 in H]; discriminate H.
    + dc_pick (dc_last mem (loc 0)) E3.
      * assert (X3 : dc_last mem (loc 0) = true) by exact E3.
        eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
        rewrite X1, X3. split; [reflexivity |].
        split; [reflexivity |]. split; [| split; reflexivity].
        cbv beta delta [dec_mem sub32 word]. reflexivity.
      * assert (X3 : dc_last mem (loc 0) = false) by exact E3.
        eexists. eexists. eexists. split; [reflexivity |]. split; [reflexivity |].
        rewrite X1, X3. split; reflexivity.
Qed.

Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable dc g ex fr : Z.
Variable rho : nat -> nat.
Hypothesis Hdc : trees dc = Some (repos rho (dec_tree g ex fr)).
Hypothesis Hid : forall p q, In p (poss (dec_tree g ex fr)) -> In q (poss (dec_tree g ex fr)) -> rho p = rho q -> p = q.
Hypothesis Hfr : trees fr = Some free_tree.
Hypothesis Hfr0 : 0 <= fr.
Hypothesis Hclz : clz_means uo.

Theorem dec_exec : forall d loc mem glo ev,
  rv_below glo g (loc 0) = true \/ dc_none mem (loc 0) = false ->
  word mem (u32 (loc 0) + 8) <= 65524 ->
  exists Od fuel tr o sf,
    exec_r uo bo trees tbl (S (S d)) dc Od fuel (mkC loc [] mem glo ev) tr o /\ outst o sf.
Proof using Hdc Hid Hfr Hfr0 Hclz.
  intros d loc mem glo ev Hlive Hcap.
  set (l := loc 0) in *.
  set (Md := dec_mem mem l).
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_f := fun i : Z => if i =? 0 then l else 0).
  assert (Hcapf : mle Md 4 (u32 (loc_f 0) + 8) <= 65524).
  { change (word Md (u32 l + 8) <= 65524). rewrite (word_ext Md mem (u32 l + 8)); [exact Hcap |].
    intros x Hx. unfold Md, dec_mem. apply stored_out. lia. }
  destruct (free_small_runs uo bo O0 loc_f [] Md glo 0%nat Hclz Hcapf (S (wts free_tree)) ltac:(lia))
    as (trf & ofr & sf & Rf & Outf & _).
  set (Od := mkO (fun _ : nat => cmem sf) (fun _ : nat => cglo sf) (fun (_ _ : nat) => 0)).
  destruct (dec_runs Od g ex fr loc [] mem glo ev Hlive (S (wts (dec_tree g ex fr))) ltac:(lia))
    as (tr0 & o & s' & Hrun & Outd & C28 & Cs).
  exists Od, (S (wts (dec_tree g ex fr))), (map (rl rho) tr0), o, s'.
  split; [| exact Outd].
  apply (exec_r_repos_back uo bo trees tbl rho (dec_tree g ex fr) (S d) dc Od _ _ tr0 o Hdc eq_refl Hid).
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
      split; [rewrite Ys; cbn [length]; lia |].
      left. split; [exact Hfr0 |].
      exists O0, (S (wts free_tree)), (mkC loc_f [] Md glo 0%nat), trf, ofr, sf.
      split; [| split; [| split; [exact Outf |]]].
      * cbn [exec_r]. exists free_tree. split; [exact Hfr |]. split; [exact Rf |].
        intros q0 x0 np0 nr0 y0 Hc0'. destruct Hc0'.
      * unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
        split; [reflexivity | split; [reflexivity |]].
        intros i Hi. destruct i as [| i]; [reflexivity | lia].
      * unfold handed_back. cbn [omem oglo Od].
        split; [reflexivity | split; [reflexivity |]].
        intros H01. discriminate H01.
Qed.

End DecRuns.

Print Assumptions dec_runs.
Print Assumptions dec_exec.

(* ══ THE GLOBALS AT THE TWO ROUTINES' CALLS ═════════════════════════════ *)

Section Glos.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac p8_norm :=
  cbv beta iota zeta delta [evals eval1 push8_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    push8_post p8_len p8_cap p8_full p8_put p8_twice p8_small p8_newcap add32 sub32 mul32 shl32 word].

Ltac p8_nf c :=
  eval cbv beta iota zeta delta [evals eval1 push8_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    push8_post p8_len p8_cap p8_full p8_put p8_twice p8_small p8_newcap add32 sub32 mul32 shl32 word] in c.

Lemma push8_glos : forall al cp dc f s tr o,
  run uo bo O f (push8_tree al cp dc) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  p8_full (cmem s) (cloc s 0) = true ->
  map cglo (calls_at tr 77) = [cglo s] /\ map cglo (calls_at tr 93) = [oglo O (cev s)]
  /\ map cglo (calls_at tr 117) = [oglo O (S (cev s))].
Proof.
  intros al cp dc f [loc stk mem glo ev] tr o E Hs Ho Hfull. cbn [cstk] in Hs. subst stk.
  cbn [cmem cloc cglo cev] in *.
  pose proof (run_evals uo bo O f (push8_tree al cp dc) _ tr o
                (eq_refl : loopfree (push8_tree al cp dc) = true) E Ho) as Ev.
  clear E Ho. revert Ev. p8_norm.
  let c' := p8_nf (p8_full mem (loc 0)) in
  match goal with
  | |- context [is0 (if c' then 0 else 1)] => destruct c' eqn:Hc'
  end;
  [change (is0 0) with true | change (is0 1) with false]; p8_norm.
  - let c2 := p8_nf (p8_small mem (loc 0)) in
    match goal with
    | |- context [is0 (if c2 then 1 else 0)] => destruct c2 eqn:?
    end;
    [change (is0 1) with false | change (is0 0) with true]; p8_norm;
    intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- _]; p8_norm; repeat split.
  - intros _. exfalso.
    assert (X : p8_full mem (loc 0) = false) by exact Hc'. rewrite X in Hfull. discriminate Hfull.
Qed.

Ltac rv_norm :=
  cbv beta iota zeta delta [evals eval1 resv_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    resv_post rv_giveup rv_len rv_cap rv_short rv_twice rv_small rv_newcap rv_below rv_shared
    add32 sub32 mul32 shl32 word].

Ltac rv_nf c :=
  eval cbv beta iota zeta delta [evals eval1 resv_tree node_run no_body pstep1 snd fst cstk cloc cmem cglo cev with_stk
    bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at arity results
    app map seq skipn firstn length Nat.leb upd_loc orb andb calls_at filter Nat.eqb outst
    resv_post rv_giveup rv_len rv_cap rv_short rv_twice rv_small rv_newcap rv_below rv_shared
    add32 sub32 mul32 shl32 word] in c.

Lemma resv_glos : forall al cp ex dc g f s tr o,
  run uo bo O f (resv_tree al cp ex dc g) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  rv_short (cmem s) (cloc s 0) (cloc s 1) = true ->
  map cglo (calls_at tr 63) = [cglo s] /\ map cglo (calls_at tr 79) = [oglo O (cev s)]
  /\ (forall y, In y (calls_at tr 112) -> cglo y = oglo O (S (cev s))).
Proof.
  intros al cp ex dc g f [loc stk mem glo ev] tr o E Hs Ho Hshort. cbn [cstk] in Hs. subst stk.
  cbn [cmem cloc cglo cev] in *.
  pose proof (run_evals uo bo O f (resv_tree al cp ex dc g) _ tr o
                (eq_refl : loopfree (resv_tree al cp ex dc g) = true) E Ho) as Ev.
  clear E Ho. revert Ev. rv_norm.
  let c' := rv_nf (rv_short mem (loc 0) (loc 1)) in
  match goal with
  | |- context [is0 (if c' then 0 else 1)] => destruct c' eqn:Hc'
  end;
  [change (is0 0) with true | change (is0 1) with false]; rv_norm.
  - let c2 := rv_nf (rv_small mem (loc 0) (loc 1)) in
    match goal with
    | |- context [is0 (if c2 then 1 else 0)] => destruct c2 eqn:?
    end;
    [change (is0 1) with false | change (is0 0) with true]; rv_norm;
    (let a' := rv_nf (rv_below (oglo O (S ev)) g (loc 0)) in
     let b' := rv_nf (rv_shared (mstore (omem O (S ev)) 4 (u32 (oval O ev 0%nat) + 4) (rv_len mem (loc 0))) (loc 0)) in
     match goal with
     | |- context [is0 (Z.land (u32 (if a' then 0 else 1)) (u32 (if b' then 1 else 0)))] =>
         destruct a' eqn:?; destruct b' eqn:?
     end);
    try change (is0 (Z.land (u32 0) (u32 1))) with true;
    try change (is0 (Z.land (u32 0) (u32 0))) with true;
    try change (is0 (Z.land (u32 1) (u32 1))) with false;
    try change (is0 (Z.land (u32 1) (u32 0))) with true;
    rv_norm;
    intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- _]; rv_norm;
    (split; [reflexivity | split; [reflexivity |]]);
    intros y Hy; first [destruct Hy as [<- | []]; reflexivity | destruct Hy].
  - intros _. exfalso.
    assert (X : rv_short mem (loc 0) (loc 1) = false) by exact Hc'. rewrite X in Hshort. discriminate Hshort.
Qed.

End Glos.

Print Assumptions push8_glos.
Print Assumptions resv_glos.

(* ══ THE EXECUTIONS ════════════════════════════════════════════════════ *)

Section Grow.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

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

Theorem push8_full_runs : forall f loc mem glo ev r,
  trees f = Some (push8_tree al cp dc) ->
  let l := loc 0 in
  let len := p8_len mem l in
  p8_full mem l = true ->
  quiet_alloc uo bo ta mem glo (p8_newcap mem l) r ->
  u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
  (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
  p8_cap mem l <= 65524 -> dc_none mem l = false ->
  exists d Or fuel tr s',
    exec_r uo bo trees tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S (S (S ev))
    /\ alloc_answer uo bo ta Or ev mem glo (p8_newcap mem l) /\ oval Or ev 0%nat = r.
Proof using Hcp Hcp0 Hal Hal0 Haw Hdc Hdc0 Hid Hfr Hfr0 Hclz.
  intros f loc mem glo ev r Hf l len Hfull
         (O1 & fa & s0 & tra & oa & sa & resta & Ra & Em0 & Eg0 & El0 & Tma & Outa & Sa)
         Hfit Hsrc Hr100 Hl100 Hdis Hcap Hcnt.
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  set (v := loc 1).
  set (A := cmem sa).
  set (gA := cglo sa).
  assert (HA : forall x, ~ (48 <= x < 100) -> ~ (u32 r <= x < u32 r + 12) -> A x = mem x).
  { destruct (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) as (r' & rest' & Sst' & Fr).
    rewrite Sa in Sst'. injection Sst' as <- _.
    intros x H1 H2. unfold A. rewrite (Fr x H1 H2). rewrite Em0. reflexivity. }
  (* the copy *)
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_c := fun i : Z => if i =? 0 then add32 r 12 else if i =? 1 then add32 l 12 else len).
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
  set (loc_d := fun i : Z => if i =? 0 then l else 0).
  destruct (dec_exec uo bo trees tbl dc gd exd fr rhod Hdc Hid Hfr Hfr0 Hclz 0%nat loc_d M3 gA 0%nat
              ltac:(right; change (dc_none M3 l = false); unfold dc_none, dc_left;
                    rewrite (word_ext M3 mem (u32 l + 0)) by (intros x Hx; apply HM3; lia); exact Hcnt)
              ltac:(change (word M3 (u32 l + 8) <= 65524);
                    rewrite (word_ext M3 mem (u32 l + 8)) by (intros x Hx; apply HM3; lia); exact Hcap))
    as (Od & fd & trd & od & sd & Exd & Outd).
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
  destruct P as (S1 & M1 & E1 & S2 & M2 & E2 & S3 & M3' & E3 & _ & Sst & _ & _ & Sev).
  destruct (push8_glos uo bo Or al cp dc 64%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)
              ltac:(cbn [cmem cloc]; exact Hfull)) as (G1 & G2 & G3).
  cbn [cglo cev] in G1, G2, G3. rewrite Og0 in G2. rewrite Og1 in G3.
  exists 1%nat, Or, 64%nat, tr0, s'.
  split; [| split; [exact Sst | split; [exact Sev | split; [| exact Ov0]]]].
  2: { exists O1, fa, s0, tra, oa, sa.
       split; [exact Ra |]. split; [exact Em0 |]. split; [exact Eg0 |]. split; [exact El0 |].
       split; [rewrite <- Em0; exact (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) |]. split; [exact Outa |].
       split; [exact Om0 |]. split; [exact Og0 |].
       exists resta. rewrite Ov0. exact Sa. }
  cbn [exec_r]. exists (push8_tree al cp dc). split; [exact Hf |]. split; [exact Hrun |].
  intros q x np nr y' Hin Hy. rewrite push8_calls in Hin. cbn [In] in Hin.
  destruct Hin as [E | [E | [E | []]]]; injection E as <- <- <- <-.
  - (* the allocator *)
    destruct (only_call tr0 77%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 77%nat y' _ Hy G1) as Yg.
    split; [rewrite Ys; cbn [length]; lia |].
    left. split; [exact Hal0 |].
    exists O1, fa, s0, tra, oa, sa.
    split; [| split; [| split; [exact Outa |]]].
    + destruct fa as [| fa']; [cbn [run] in Ra; injection Ra as _ <-; destruct Outa |].
      cbn [exec_r]. exists ta. split; [exact Hal |]. split; [exact Ra |].
      intros q0 x0 np0 nr0 y0 Hc0' Hy0. exfalso. exact (Tma q0 y0 Hy0 (calls_wild ta q0 x0 np0 nr0 Hc0')).
    + unfold entered. rewrite Ym, Yg, Ys.
      split; [exact Em0 | split; [exact Eg0 |]].
      intros i Hi. destruct i as [| i]; [exact El0 | lia].
    + unfold handed_back. rewrite Ye, Om0, Og0, Ov0.
      split; [reflexivity | split; [reflexivity |]].
      intros _. exists resta. exact Sa.
  - (* the copying routine *)
    destruct (only_call tr0 93%nat y' _ _ _ Hy S2 M2 E2) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 93%nat y' _ Hy G2) as Yg.
    split; [rewrite Ys; cbn [length]; lia |].
    left. split; [exact Hcp0 |].
    exists O0, Fc, (mkC loc_c [] A gA 0%nat), trc, (ONext (mkC locc [] Cm gA 0%nat)), (mkC locc [] Cm gA 0%nat).
    split; [| split; [| split; [reflexivity |]]].
    + cbn [exec_r]. exists copy_tree. split; [exact Hcp |]. split; [exact Rc |].
      intros q0 x0 np0 nr0 y0 Hc0'. destruct Hc0'.
    + unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
      split; [reflexivity | split; [reflexivity |]].
      intros i Hi. destruct i as [| [| [| i]]]; try lia; reflexivity.
    + unfold handed_back. cbn [cmem cglo]. rewrite Ye, Om1, Og1.
      split; [reflexivity | split; [reflexivity |]].
      intros H01. discriminate H01.
  - (* the routine that gives the old list up *)
    destruct (only_call tr0 117%nat y' _ _ _ Hy S3 M3' E3) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 117%nat y' _ Hy G3) as Yg.
    split; [rewrite Ys; cbn [length]; lia |].
    left. split; [exact Hdc0 |].
    exists Od, fd, (mkC loc_d [] M3 gA 0%nat), trd, od, sd.
    split; [exact Exd |]. split; [| split; [exact Outd |]].
    + unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
      split; [reflexivity | split; [reflexivity |]].
      intros i Hi. destruct i as [| i]; [reflexivity | lia].
    + unfold handed_back. rewrite Ye, Om2, Og2.
      split; [reflexivity | split; [reflexivity |]].
      intros H01. discriminate H01.
Qed.

Theorem resv_short_runs : forall f ex g loc mem glo ev r,
  trees f = Some (resv_tree al cp ex dc g) ->
  let l := loc 0 in
  let n := loc 1 in
  let len := rv_len mem l in
  rv_short mem l n = true ->
  quiet_alloc uo bo ta mem glo (rv_newcap mem l n) r ->
  u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
  (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
  rv_cap mem l <= 65524 -> rv_shared mem l = false -> dc_none mem l = false ->
  exists d Or fuel tr s',
    exec_r uo bo trees tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S (S (S ev))
    /\ alloc_answer uo bo ta Or ev mem glo (rv_newcap mem l n) /\ oval Or ev 0%nat = r.
Proof using Hcp Hcp0 Hal Hal0 Haw Hdc Hdc0 Hid Hfr Hfr0 Hclz.
  intros f ex g loc mem glo ev r Hf l n len Hshort
         (O1 & fa & s0 & tra & oa & sa & resta & Ra & Em0 & Eg0 & El0 & Tma & Outa & Sa)
         Hfit Hsrc Hr100 Hl100 Hdis Hcap Hsh Hcnt.
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  set (A := cmem sa).
  set (gA := cglo sa).
  assert (HA : forall x, ~ (48 <= x < 100) -> ~ (u32 r <= x < u32 r + 12) -> A x = mem x).
  { destruct (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) as (r' & rest' & Sst' & Fr).
    rewrite Sa in Sst'. injection Sst' as <- _.
    intros x H1 H2. unfold A. rewrite (Fr x H1 H2). rewrite Em0. reflexivity. }
  (* the copy *)
  set (O0 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0)).
  set (loc_c := fun i : Z => if i =? 0 then add32 r 12 else if i =? 1 then add32 l 12 else len).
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
  assert (Hns : rv_shared M2 l = false).
  { unfold rv_shared. rewrite (word_ext M2 mem (u32 l + 0)) by (intros x Hx; apply HM2; lia). exact Hsh. }
  (* the old list given up *)
  set (loc_d := fun i : Z => if i =? 0 then l else 0).
  destruct (dec_exec uo bo trees tbl dc gd exd fr rhod Hdc Hid Hfr Hfr0 Hclz 0%nat loc_d M2 gA 0%nat
              ltac:(right; change (dc_none M2 l = false); unfold dc_none, dc_left;
                    rewrite (word_ext M2 mem (u32 l + 0)) by (intros x Hx; apply HM2; lia); exact Hcnt)
              ltac:(change (word M2 (u32 l + 8) <= 65524);
                    rewrite (word_ext M2 mem (u32 l + 8)) by (intros x Hx; apply HM2; lia); exact Hcap))
    as (Od & fd & trd & od & sd & Exd & Outd).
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
  { destruct (rv_below gA g l); [exact Rest |]. rewrite Hns in Rest. exact Rest. }
  destruct Give as (C106 & S4 & M4 & E4 & s' & Eo & Sst & _ & _ & Sev). subst o.
  destruct (resv_glos uo bo Or al cp ex dc g 63%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)
              ltac:(cbn [cmem cloc]; exact Hshort)) as (G1 & G2 & G3).
  cbn [cglo cev] in G1, G2, G3. rewrite Og0 in G2. rewrite Og1 in G3.
  exists 1%nat, Or, 63%nat, tr0, s'.
  split; [| split; [exact Sst | split; [exact Sev | split; [| exact Ov0]]]].
  2: { exists O1, fa, s0, tra, oa, sa.
       split; [exact Ra |]. split; [exact Em0 |]. split; [exact Eg0 |]. split; [exact El0 |].
       split; [rewrite <- Em0; exact (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) |]. split; [exact Outa |].
       split; [exact Om0 |]. split; [exact Og0 |].
       exists resta. rewrite Ov0. exact Sa. }
  cbn [exec_r]. exists (resv_tree al cp ex dc g). split; [exact Hf |]. split; [exact Hrun |].
  intros q x np nr y' Hin Hy. rewrite resv_calls in Hin. cbn [In] in Hin.
  destruct Hin as [E | [E | [E | [E | []]]]]; injection E as <- <- <- <-.
  - (* the allocator *)
    destruct (only_call tr0 63%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 63%nat y' _ Hy G1) as Yg.
    split; [rewrite Ys; cbn [length]; lia |].
    left. split; [exact Hal0 |].
    exists O1, fa, s0, tra, oa, sa.
    split; [| split; [| split; [exact Outa |]]].
    + destruct fa as [| fa']; [cbn [run] in Ra; injection Ra as _ <-; destruct Outa |].
      cbn [exec_r]. exists ta. split; [exact Hal |]. split; [exact Ra |].
      intros q0 x0 np0 nr0 y0 Hc0' Hy0. exfalso. exact (Tma q0 y0 Hy0 (calls_wild ta q0 x0 np0 nr0 Hc0')).
    + unfold entered. rewrite Ym, Yg, Ys.
      split; [exact Em0 | split; [exact Eg0 |]].
      intros i Hi. destruct i as [| i]; [exact El0 | lia].
    + unfold handed_back. rewrite Ye, Om0, Og0, Ov0.
      split; [reflexivity | split; [reflexivity |]].
      intros _. exists resta. exact Sa.
  - (* the copying routine *)
    destruct (only_call tr0 79%nat y' _ _ _ Hy S2 M2' E2) as (Ys & Ym & Ye).
    pose proof (only_glo tr0 79%nat y' _ Hy G2) as Yg.
    split; [rewrite Ys; cbn [length]; lia |].
    left. split; [exact Hcp0 |].
    exists O0, Fc, (mkC loc_c [] A gA 0%nat), trc, (ONext (mkC locc [] Cm gA 0%nat)), (mkC locc [] Cm gA 0%nat).
    split; [| split; [| split; [reflexivity |]]].
    + cbn [exec_r]. exists copy_tree. split; [exact Hcp |]. split; [exact Rc |].
      intros q0 x0 np0 nr0 y0 Hc0'. destruct Hc0'.
    + unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
      split; [reflexivity | split; [reflexivity |]].
      intros i Hi. destruct i as [| [| [| i]]]; try lia; reflexivity.
    + unfold handed_back. cbn [cmem cglo]. rewrite Ye, Om1, Og1.
      split; [reflexivity | split; [reflexivity |]].
      intros H01. discriminate H01.
  - (* the trap's call: not come to *)
    exfalso. pose proof (in_calls_at tr0 106%nat y' Hy) as I. rewrite C106 in I. destruct I.
  - (* the routine that gives the old list up *)
    destruct (only_call tr0 112%nat y' _ _ _ Hy S4 M4 E4) as (Ys & Ym & Ye).
    pose proof (G3 y' (in_calls_at tr0 112%nat y' Hy)) as Yg.
    split; [rewrite Ys; cbn [length]; lia |].
    left. split; [exact Hdc0 |].
    exists Od, fd, (mkC loc_d [] M2 gA 0%nat), trd, od, sd.
    split; [exact Exd |]. split; [| split; [exact Outd |]].
    + unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
      split; [reflexivity | split; [reflexivity |]].
      intros i Hi. destruct i as [| i]; [reflexivity | lia].
    + unfold handed_back. rewrite Ye, Om2, Og2.
      split; [reflexivity | split; [reflexivity |]].
      intros H01. discriminate H01.
Qed.

End Grow.

Print Assumptions push8_full_runs.
Print Assumptions resv_short_runs.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Lemma dec_shape_inj : forall wasm dc,
  dec_shape (module_trees wasm) dc = true ->
  0 <= dc /\ exists rho g ex fr,
    tab (module_trees wasm) dc = Some (repos rho (dec_tree g ex fr))
    /\ (forall p q, In p (poss (dec_tree g ex fr)) -> In q (poss (dec_tree g ex fr)) -> rho p = rho q -> p = q)
    /\ 0 <= fr /\ tab (module_trees wasm) fr = Some free_tree.
Proof.
  intros wasm dc H. unfold dec_shape in H.
  destruct (tab (module_trees wasm) dc) as [t|] eqn:Et; [| discriminate H].
  destruct (dec_parts t) as [[[g ex] fr]|]; [| discriminate H].
  apply andb_true_iff in H. destruct H as [H1 H2].
  destruct (same_upto_inj wasm _ dc H1) as (H0 & rho & Er & Hi). rewrite Et in Er.
  destruct (tab_at wasm fr free_tree H2) as [F0 Tf].
  split; [exact H0 |]. exists rho, g, ex, fr.
  split; [exact Er |]. split; [exact Hi |]. split; [exact F0 | exact Tf].
Qed.

(* The allocator's quiet run, shown to be there: a class's block from the
   frontier. *)
Lemma bump_quiet : forall wasm al,
  alloc_shape (module_trees wasm) al = true ->
  exists ta gl,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo mem (glo : Z -> Z) n msz,
    let sz := al_sz n in
    let p := glo gl in
    al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
    al_wrap uo p sz = false -> al_short uo msz p sz = false ->
    quiet_alloc uo bo ta mem glo n p.
Proof.
  intros wasm al Ea.
  destruct (alloc_shape_bump wasm al Ea) as (ta & gl & Fa & Ta & Hbump).
  exists ta, gl. split; [exact Ta |].
  intros uo bo mem glo n msz sz p Hov Hcl Hh Hwr Hsh.
  set (O1 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => msz)).
  set (loc_a := fun i : Z => if i =? 0 then n else 0).
  destruct (Hbump uo bo O1 loc_a [] mem glo 0%nat Hov Hcl Hh Hwr Hsh (S Fa) ltac:(lia))
    as (tra & sa & Ra & Tma & Sa & _).
  exists O1, (S Fa), (mkC loc_a [] mem glo 0%nat), tra, (ONext sa), sa, [].
  split; [exact Ra |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
  split; [exact Tma |]. split; [reflexivity | exact Sa].
Qed.

Print Assumptions dec_shape_inj.
Print Assumptions bump_quiet.

(* ── adding to a full list ── *)

Theorem push8s_heap_runs : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall loc mem glo ev r,
    let l := loc 0 in
    let len := p8_len mem l in
    p8_full mem l = true ->
    quiet_alloc uo bo ta mem glo (p8_newcap mem l) r ->
    u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    p8_cap mem l <= 65524 -> dc_none mem l = false ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ alloc_answer uo bo ta Or ev mem glo (p8_newcap mem l) /\ oval Or ev 0%nat = r.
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
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz loc mem glo ev r.
  exact (push8_full_runs uo bo (tab (module_trees wasm)) tbl al cp dc gd exd fr rhod ta
           T2 Hc0 Ta A0 Aw Td D0 Hid Tf F0 Hclz f loc mem glo ev r T1).
Qed.

Print Assumptions push8s_heap_runs.

(* ... and the list that execution ends with. *)
Theorem push8s_heap_pushed : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall loc mem glo ev r,
    let l := loc 0 in
    let v := loc 1 in
    let len := p8_len mem l in
    p8_full mem l = true ->
    quiet_alloc uo bo ta mem glo (p8_newcap mem l) r ->
    u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    p8_cap mem l <= 65524 -> dc_none mem l = false ->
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
  destruct (push8s_heap_runs wasm cs f al cp dc H) as (ta & Ta & Runs).
  destruct (push8s_heap_grown wasm cs f al cp dc H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz loc mem glo ev r l v len Hfull Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap Hcnt.
  destruct (Runs uo bo tbl Hclz loc mem glo ev r Hfull Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap Hcnt)
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov).
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') He eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hfull Hans Hfit Hsrc Hr100 Hl100 Hdis Hcap).
  destruct R as (_ & _ & R1 & R2 & R3 & R4).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sev |].
  split; [exact R1 |]. split; [exact R2 |]. split; [exact R3 | exact R4].
Qed.

Print Assumptions push8s_heap_pushed.

(* The allocator's run shown to be there. *)
Theorem push8s_heap_bump : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists gl,
  forall uo bo tbl, clz_means uo ->
  forall loc mem (glo : Z -> Z) ev msz,
    let l := loc 0 in
    let v := loc 1 in
    let len := p8_len mem l in
    let n := p8_newcap mem l in
    let sz := al_sz n in
    let p := glo gl in
    p8_full mem l = true ->
    al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
    al_wrap uo p sz = false -> al_short uo msz p sz = false ->
    u32 p + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 p -> 100 <= u32 l ->
    (u32 p + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 p /\ u32 l + 16 <= u32 p)) ->
    p8_cap mem l <= 65524 -> dc_none mem l = false ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [p] /\ cev s' = S (S (S ev))
      /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 p + 12 + i) = mbyte mem (u32 l + 12 + i))
      /\ (forall j, 0 <= j < 8 -> mbyte (cmem s') (u32 p + 12 + u32 len + j) = (v / 256 ^ j) mod 256)
      /\ word (cmem s') (u32 p + 4) = (u32 len + 8) mod M32
      /\ (forall a, ~ (u32 p <= a < u32 p + 12 + u32 len + 8) -> ~ (u32 l <= a < u32 l + 4) ->
            ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs f al cp dc H.
  destruct (push8s_heap_pushed wasm cs f al cp dc H) as (ta & Ta & Push).
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { unfold push8s_heap in H. apply in_map_iff in H. destruct H as ([[[f' al'] cp'] dc'] & E & _).
    injection E as -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (bump_quiet wasm al Ea) as (ta' & gl & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists gl. intros uo bo tbl Hclz loc mem glo ev msz l v len n sz p Hfull Hov Hcl Hh Hwr Hsh.
  exact (Push uo bo tbl Hclz loc mem glo ev p Hfull (Hq uo bo mem glo n msz Hov Hcl Hh Hwr Hsh)).
Qed.

Print Assumptions push8s_heap_bump.

(* ── making room in a list ── *)

Theorem resvs_heap_runs : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall loc mem glo ev r,
    let l := loc 0 in
    let n := loc 1 in
    let len := rv_len mem l in
    rv_short mem l n = true ->
    quiet_alloc uo bo ta mem glo (rv_newcap mem l n) r ->
    u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    rv_cap mem l <= 65524 -> rv_shared mem l = false -> dc_none mem l = false ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ alloc_answer uo bo ta Or ev mem glo (rv_newcap mem l n) /\ oval Or ev 0%nat = r.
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
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz loc mem glo ev r.
  exact (resv_short_runs uo bo (tab (module_trees wasm)) tbl al cp dc gd exd fr rhod ta
           T2 Hc0 Ta A0 Aw Td D0 Hid Tf F0 Hclz f ex g loc mem glo ev r T1).
Qed.

Print Assumptions resvs_heap_runs.

Theorem resvs_heap_roomed : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall loc mem glo ev r,
    let l := loc 0 in
    let n := loc 1 in
    let len := rv_len mem l in
    rv_short mem l n = true ->
    quiet_alloc uo bo ta mem glo (rv_newcap mem l n) r ->
    u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    rv_cap mem l <= 65524 -> rv_shared mem l = false -> dc_none mem l = false ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte mem (u32 l + 12 + i))
      /\ word (cmem s') (u32 r + 4) = u32 len
      /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len) -> ~ (u32 l <= a < u32 l + 4) ->
            ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs f al cp ex dc g H.
  destruct (resvs_heap_runs wasm cs f al cp ex dc g H) as (ta & Ta & Runs).
  destruct (resvs_heap_grown wasm cs f al cp ex dc g H) as (ta' & Ta' & Grown).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz loc mem glo ev r l n len Hshort Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap Hsh Hcnt.
  destruct (Runs uo bo tbl Hclz loc mem glo ev r Hshort Hq Hfit Hsrc Hr100 Hl100 Hdis Hcap Hsh Hcnt)
    as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov).
  pose proof (Grown uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') He eq_refl s' eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hshort Hans Hfit Hsrc Hr100 Hl100 Hdis Hcap).
  destruct R as (_ & _ & R1 & R2 & R3).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sev |].
  split; [exact R1 |]. split; [exact R2 | exact R3].
Qed.

Print Assumptions resvs_heap_roomed.

Theorem resvs_heap_bump : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists gl,
  forall uo bo tbl, clz_means uo ->
  forall loc mem (glo : Z -> Z) ev msz,
    let l := loc 0 in
    let n := loc 1 in
    let len := rv_len mem l in
    let m := rv_newcap mem l n in
    let sz := al_sz m in
    let p := glo gl in
    rv_short mem l n = true ->
    al_over m = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
    al_wrap uo p sz = false -> al_short uo msz p sz = false ->
    u32 p + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 p -> 100 <= u32 l ->
    (u32 p + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 p /\ u32 l + 16 <= u32 p)) ->
    rv_cap mem l <= 65524 -> rv_shared mem l = false -> dc_none mem l = false ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [p] /\ cev s' = S (S (S ev))
      /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 p + 12 + i) = mbyte mem (u32 l + 12 + i))
      /\ word (cmem s') (u32 p + 4) = u32 len
      /\ (forall a, ~ (u32 p <= a < u32 p + 12 + u32 len) -> ~ (u32 l <= a < u32 l + 4) ->
            ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs f al cp ex dc g H.
  destruct (resvs_heap_roomed wasm cs f al cp ex dc g H) as (ta & Ta & Room).
  assert (Ea : alloc_shape (module_trees wasm) al = true).
  { unfold resvs_heap in H. apply in_map_iff in H.
    destruct H as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
    injection E as -> -> -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. exact (proj2 E). }
  destruct (bump_quiet wasm al Ea) as (ta' & gl & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists gl. intros uo bo tbl Hclz loc mem glo ev msz l n len m sz p Hshort Hov Hcl Hh Hwr Hsh.
  exact (Room uo bo tbl Hclz loc mem glo ev p Hshort (Hq uo bo mem glo m msz Hov Hcl Hh Hwr Hsh)).
Qed.

Print Assumptions resvs_heap_bump.
