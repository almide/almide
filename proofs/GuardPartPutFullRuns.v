(* Almide trust spine — a put into a FULL keyed table: THERE IS an execution
   that follows its three calls.

   GuardPartPutRuns.v shows an execution of the put when the table has room.
   For a full table it did not: the put calls the allocator and the free
   routine, and no run of either was shown to be there. With
   GuardPartAllocRuns.v (the allocator takes a class's block from the
   frontier) and GuardPartFreeRuns.v (the free routine gives a class's block
   back) there is:

     put_full_runs   the put, from an empty stack, on a table that is full
                     (its count its room), a tree with no cycle, when
                       - SOME run of the allocator's tree from the memory and
                         the globals entered, the size the put asks in its
                         first local, comes to no call, no growing of memory
                         and no loop, and ends with `r` on its stack
                         (whichever path: from the frontier, or off a class's
                         list);
                       - `r` lies at 100 or above, apart from the old table's
                         block, and a table of twice the room there lies in
                         the address space;
                       - the old table's capacity word is at most 65524 and
                         `i32.clz` is the count of leading zeros:
                     has an execution that follows its calls -- of the
                     allocator's own tree, of the free routine's, of the
                     insert routine's on the new table -- and ends at its
                     end with `r` returned, three answers taken;
                     and the answer to its call of the allocator is
                     GuardPartHeapCalls.v's `alloc_answer` (the end of a run
                     of the allocator's tree that grew no memory).

   The answers the execution is given are the ends of those three runs.

     msets_heap_full_runs
                     of a module's put: a row `true` of GuardPartPutHeap.v's
                     list `msets_heap` (the put's own list, the allocator's
                     body the allocator's, the release's the free routine's)
                     whose comparison `cmps_all` answers `true` for (the
                     strings' order).
     msets_heap_bump_put
                     the same with the allocator's run SHOWN to be there
                     (GuardPartAllocRuns.v: the size has a class whose free
                     list is empty, the class's block from the frontier does
                     not wrap and ends within memory of `msz` pages; `r` the
                     frontier, above the old table's block).
     msets_heap_full_put
                     ... and, the table's room at least 1, THE TABLE IT ENDS
                     WITH (GuardPartPutHeap.v's `msets_heap_grow` of that
                     execution): `tab_room (c + 1)` at the frontier, the room
                     twice what it was, and no byte of the memory entered
                     changed but the new table's block, its header, the old
                     table's first payload word and the list heads.

   NOT SAID: that the block the allocator answers is apart from every live
   block (the heap's invariant); that the allocator's run off a class's list
   is there (its run from the frontier is: GuardPartAllocRuns.v); which child word holds what, the heights, that
   the tree is balanced or ordered (GuardPartInsState.v says the state as a
   function; no invariant of the tree is shown kept). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardPartFreeTop GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap.
Import ListNotations.
Open Scope Z_scope.

(* ── three answers, by the count of answers taken ── *)

Definition pick3 {X : Type} (ev : nat) (a b c : X) (e : nat) : X :=
  if Nat.eqb e ev then a else if Nat.eqb e (S ev) then b else c.

Lemma pick3_0 : forall (X : Type) ev (a b c : X), pick3 ev a b c ev = a.
Proof. intros X ev a b c. unfold pick3. rewrite Nat.eqb_refl. reflexivity. Qed.

Lemma pick3_1 : forall (X : Type) ev (a b c : X), pick3 ev a b c (S ev) = b.
Proof.
  intros X ev a b c. unfold pick3.
  replace (Nat.eqb (S ev) ev) with false by (symmetry; apply Nat.eqb_neq; lia).
  rewrite Nat.eqb_refl. reflexivity.
Qed.

Lemma pick3_2 : forall (X : Type) ev (a b c : X), pick3 ev a b c (S (S ev)) = c.
Proof.
  intros X ev a b c. unfold pick3.
  replace (Nat.eqb (S (S ev)) ev) with false by (symmetry; apply Nat.eqb_neq; lia).
  replace (Nat.eqb (S (S ev)) (S ev)) with false by (symmetry; apply Nat.eqb_neq; lia).
  reflexivity.
Qed.

(* ── the one state at a call ── *)

Lemma only_call : forall tr q y st M k,
  In (q, y) tr -> map cstk (calls_at tr q) = [st] -> map cmem (calls_at tr q) = [M] ->
  map cev (calls_at tr q) = [k] -> cstk y = st /\ cmem y = M /\ cev y = k.
Proof.
  intros tr q y st M k Hy H1 H2 H3. pose proof (in_calls_at tr q y Hy) as Iy.
  destruct (calls_at tr q) as [|z [|w r]]; try discriminate H1.
  cbn [map] in H1, H2, H3. injection H1 as H1. injection H2 as H2. injection H3 as H3.
  destruct Iy as [<- | []]. repeat split; assumption.
Qed.

Lemma only_glo : forall tr q y G,
  In (q, y) tr -> map cglo (calls_at tr q) = [G] -> cglo y = G.
Proof.
  intros tr q y G Hy H1. pose proof (in_calls_at tr q y Hy) as Iy.
  destruct (calls_at tr q) as [|z [|w r]]; try discriminate H1.
  cbn [map] in H1. injection H1 as H1. destruct Iy as [<- | []]. exact H1.
Qed.

(* ── a call's byte is a wild byte ── *)

Lemma calls_wild_all : forall b,
  Forall (fun n => forall q x np nr, In (q, x, np, nr) (calls1 n) -> In q (wild1 n)) b ->
  forall q x np nr, In (q, x, np, nr) (flat_map calls1 b) -> In q (flat_map wild1 b).
Proof.
  intros b H. induction H as [|n r Hn _ IH]; intros q x np nr Hq; [destruct Hq |].
  cbn [flat_map] in *. apply in_app_or in Hq. apply in_or_app.
  destruct Hq as [Hq | Hq]; [left; exact (Hn q x np nr Hq) | right; exact (IH q x np nr Hq)].
Qed.

Lemma calls1_wild : forall n q x np nr, In (q, x, np, nr) (calls1 n) -> In q (wild1 n).
Proof.
  apply (each_node (fun n => forall q x np nr, In (q, x, np, nr) (calls1 n) -> In q (wild1 n))).
  - intros p res body H q x np nr Hq. cbn [calls1] in Hq. cbn [wild1]. exact (calls_wild_all body H q x np nr Hq).
  - intros p res body H q x np nr Hq. cbn [calls1] in Hq. cbn [wild1]. right.
    exact (calls_wild_all body H q x np nr Hq).
  - intros p res he thn els Ht He q x np nr Hq. cbn [calls1] in Hq. cbn [wild1].
    apply in_app_or in Hq. apply in_or_app.
    destruct Hq as [Hq | Hq];
      [left; exact (calls_wild_all thn Ht q x np nr Hq) | right; exact (calls_wild_all els He q x np nr Hq)].
  - intros n. destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d
                             | p | p | p x0 np0 nr0 | p np0 nr0 wm]; try exact I;
      intros q x np nr Hq; cbn [calls1] in Hq; try (destruct Hq; fail).
    destruct Hq as [E | []]. injection E as <- _ _ _. left. reflexivity.
Qed.

Lemma calls_wild : forall T q x np nr, In (q, x, np, nr) (calls T) -> In q (wild T).
Proof.
  intros T q x np nr Hq. unfold calls in Hq. unfold wild. apply (calls_wild_all T) with (x := x) (np := np) (nr := nr);
    [| exact Hq].
  apply Forall_forall. intros n _. exact (calls1_wild n).
Qed.

(* ── the two memories ── *)

Lemma al_mem_out : forall uo m p n sz x, ~ (u32 p <= x < u32 p + 12) -> al_mem uo m p n sz x = m x.
Proof. intros uo m p n sz x H. unfold al_mem. rewrite !stored_out by lia. reflexivity. Qed.

Lemma grown_out : forall A mem t r c x,
  ms_cap mem t = c -> arr_fits c r -> 0 <= c ->
  ~ (u32 r + 12 <= x < u32 r + 36 + 16 * (c + 1)) -> ms_grown A mem t r x = A x.
Proof.
  intros A mem t r c x Ecap Fr C0 Hx.
  pose proof (u32_range r) as Br. unfold arr_fits in Fr.
  assert (E12 : u32 (add32 r 12) = u32 r + 12) by (apply add32_small; lia).
  assert (Ecp : u32 (ms_copied mem t) = 24 + 16 * (c + 1)).
  { unfold ms_copied. rewrite Ecap.
    assert (Uc : u32 c = c) by (unfold u32; apply Z.mod_small; lia).
    rewrite size_is; rewrite Uc; lia. }
  unfold ms_grown. rewrite stored_out by lia. rewrite mcopy_out by (rewrite E12, Ecp; lia). reflexivity.
Qed.

(* ── the globals at the put's three calls ── *)

Section Glos.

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

Lemma mset_glos : forall al dc ins f s tr o,
  run uo bo O f (mset_tree al dc ins) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  ms_room (cmem s) (cloc s 0) = false ->
  map cglo (calls_at tr 34) = [cglo s] /\ map cglo (calls_at tr 75) = [oglo O (cev s)]
  /\ map cglo (calls_at tr 123) = [oglo O (S (cev s))].
Proof.
  intros al dc ins f [loc stk mem glo ev] tr o E Hs Ho Hroom. cbn [cstk] in Hs. subst stk.
  cbn [cmem cloc cglo cev] in *.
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
  - intros Ev. apply pair_equal_spec in Ev. destruct Ev as [<- _]. ms_norm. repeat split.
Qed.

End Glos.

Print Assumptions mset_glos.
Print Assumptions calls_wild.

(* ══ THE EXECUTION ═════════════════════════════════════════════════════ *)

(* A run of the allocator's tree from the memory `mem`, the globals `glo`
   and the size `n`, that comes to none of the tree's wild bytes and ends
   with `r` on its stack. *)
Definition quiet_alloc (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (ta : list node)
  (mem glo : Z -> Z) (n r : Z) : Prop :=
  exists O1 fuel s0 tra oa sa rest,
    run uo bo O1 fuel ta s0 = (tra, oa) /\ cmem s0 = mem /\ cglo s0 = glo /\ cloc s0 0 = n
    /\ (forall q y, In (q, y) tra -> ~ In q (wild ta)) /\ outst oa sa /\ cstk sa = r :: rest.

Section Full.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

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

Theorem put_full_runs : forall t mem c (rk : Z -> nat) loc glo ev r,
  let n := ms_size mem t in
  tab_ok c t mem -> ms_cap mem t = c -> arr_fits c t ->
  (forall i, 1 <= i <= c ->
     (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
  loc 0 = t -> ms_room mem t = false ->
  quiet_alloc uo bo ta mem glo n r ->
  arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
  (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
  word mem (u32 t + 8) <= 65524 ->
  exists d Or fuel tr s',
    exec_r uo bo trees tbl d fm Or fuel (mkC loc [] mem glo ev) tr (ONext s')
    /\ cstk s' = [r] /\ cev s' = S (S (S ev))
    /\ alloc_answer uo bo ta Or ev mem glo n /\ oval Or ev 0%nat = r.
Proof using Hm Hf Hb Hra Hrb Hc Hcc Hcr Hf0 Hb0 Hra0 Hrb0 Hc0 Him Hif Hib Hal Hal0 Haw Hdc Hdc0 Hclz.
  intros t mem c rk loc glo ev r n HT Ecap Ft Hrk Ht Hroom
         (O1 & fa & s0 & tra & oa & sa & resta & Ra & Em0 & Eg0 & El0 & Tma & Outa & Sa)
         Fp Hp100 Ht100 Hab Hcap.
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
  set (loc_f := fun i : Z => if i =? 0 then t else 0).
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
  set (loc' := fun i : Z => if i =? 0 then r else if i =? 1 then root
                 else if i =? 2 then loc 1 else if i =? 3 then loc 2 else if i =? 4 then loc 3
                 else if i =? 5 then loc 4 else ms_key Fm (loc 1) (loc 2) (loc 3) (loc 4)).
  assert (Ur : u32 (loc' 1) = root) by (change (loc' 1) with root; apply word_u32).
  set (k := S (rk root)).
  destruct (ins_runs_at uo bo trees tbl f cmp bal ra rb tc rhof rhob Hf Hb Hra Hrb Hc Hcc Hcr Hf0 Hb0 Hra0 Hrb0 Hc0
              Hif Hib r Fm c rk Frc HKp Hrkp k loc' [] gA (S (S ev)) eq_refl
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
  destruct P as (S1 & M1 & E1 & S2 & M2 & E2 & S3 & M3 & E3 & _ & Sst & _ & _ & Sev).
  destruct (mset_glos uo bo Or al dc f 69%nat _ tr0 _ Hrun eq_refl ltac:(discriminate)
              ltac:(cbn [cmem cloc]; rewrite Ht; exact Hroom)) as (G1 & G2' & G3).
  cbn [cglo cev] in G1, G2', G3. rewrite Og0 in G2'. rewrite Og1 in G3.
  exists (S (S (S k))), Or, 69%nat, (map (rl rhom) tr0), s'.
  split; [| split; [exact Sst | split; [exact Sev | split; [| exact Ov0]]]].
  2: { exists O1, fa, s0, tra, oa, sa.
       split; [exact Ra |]. split; [exact Em0 |]. split; [exact Eg0 |]. split; [exact El0 |].
       split; [rewrite <- Em0; exact (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) |]. split; [exact Outa |].
       split; [exact Om0 |]. split; [exact Og0 |].
       exists resta. rewrite Ov0. exact Sa. }
  apply (exec_r_repos_back uo bo trees tbl rhom (mset_tree al dc f) (S (S k)) fm Or 69%nat _ tr0
           (ONext s') Hm eq_refl Him).
  - intros q x np nr Hin. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- _ _ _; apply has_in; reflexivity.
  - exact Hrun.
  - intros q x np nr y' Hin Hy. rewrite mset_calls in Hin. cbn [In] in Hin.
    destruct Hin as [E | [E | [E | []]]]; injection E as <- <- <- <-.
    + (* the allocator *)
      destruct (only_call tr0 34%nat y' _ _ _ Hy S1 M1 E1) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 34%nat y' _ Hy G1) as Yg.
      split; [rewrite Ys; cbn [length]; lia |].
      left. split; [exact Hal0 |].
      exists O1, fa, s0, tra, oa, sa.
      split; [| split; [| split; [exact Outa |]]].
      * destruct fa as [| fa']; [cbn [run] in Ra; injection Ra as _ <-; destruct Outa |].
        cbn [exec_r]. exists ta. split; [exact Hal |]. split; [exact Ra |].
        intros q0 x0 np0 nr0 y0 Hc0' Hy0. exfalso. exact (Tma q0 y0 Hy0 (calls_wild ta q0 x0 np0 nr0 Hc0')).
      * unfold entered. rewrite Ym, Yg, Ys.
        split; [exact Em0 | split; [exact Eg0 |]].
        intros i Hi. destruct i as [| i]; [exact El0 | lia].
      * unfold handed_back. rewrite Ye, Om0, Og0, Ov0.
        split; [reflexivity | split; [reflexivity |]].
        intros _. exists resta. exact Sa.
    + (* the free routine *)
      destruct (only_call tr0 75%nat y' _ _ _ Hy S2 M2 E2) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 75%nat y' _ Hy G2') as Yg.
      split; [rewrite Ys; cbn [length]; lia |].
      left. split; [exact Hdc0 |].
      exists O0, (S (wts free_tree)), (mkC loc_f [] G gA 0%nat), trf, ofr, sf.
      split; [| split; [| split; [exact Outf |]]].
      * cbn [exec_r]. exists free_tree. split; [exact Hdc |]. split; [exact Rf |].
        intros q0 x0 np0 nr0 y0 Hc0'. destruct Hc0'.
      * unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
        split; [reflexivity | split; [reflexivity |]].
        intros i Hi. destruct i as [| i]; [reflexivity | lia].
      * unfold handed_back. rewrite Ye, Om1, Og1.
        split; [symmetry; exact Mf | split; [symmetry; exact Gf |]].
        intros H01. discriminate H01.
    + (* the insert routine *)
      destruct (only_call tr0 123%nat y' _ _ _ Hy S3 M3 E3) as (Ys & Ym & Ye).
      pose proof (only_glo tr0 123%nat y' _ Hy G3) as Yg.
      split; [rewrite Ys; cbn [length]; lia |].
      left. split; [exact Hf0 |].
      exists O2, F2, (mkC loc' [] Fm gA (S (S ev))), tr2, o2, s2.
      split; [exact Ex2 |]. split; [| split; [exact Out2 |]].
      * unfold entered. cbn [cmem cglo cloc]. rewrite Ym, Yg, Ys.
        split; [reflexivity | split; [reflexivity |]].
        intros i Hi.
        destruct i as [| [| [| [| [| [| [| i]]]]]]]; try lia; reflexivity.
      * unfold handed_back. rewrite Ye, Om2, Og2, Ov2.
        split; [reflexivity |]. split; [symmetry; exact G2 |].
        intros _. exists rest2. exact St2.
Qed.

End Full.

Print Assumptions put_full_runs.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

(* Whatever path the allocator's quiet run takes. *)
Theorem msets_heap_full_runs : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall t mem c (rk : Z -> nat) loc glo ev r,
    let n := ms_size mem t in
    tab_ok c t mem -> ms_cap mem t = c -> arr_fits c t ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    loc 0 = t -> ms_room mem t = false ->
    quiet_alloc uo bo ta mem glo n r ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word mem (u32 t + 8) <= 65524 ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl d f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ alloc_answer uo bo ta Or ev mem glo n /\ oval Or ev 0%nat = r.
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
  exists ta. split; [exact Ta |]. intros uo bo tbl Hclz.
  exact (put_full_runs uo bo (tab (module_trees wasm)) tbl f al dc ins cmp bal ra rb cmp_tree rhom rhof rhob
           T1 T2 T3 T4 T5 T6 eq_refl (cmp_tree_runs uo bo) I0 B0 Ra0 Rb0 C0 Him Hif Hib
           ta Ta A0 Aw Td D0 Hclz).
Qed.

Print Assumptions msets_heap_full_runs.

(* ... and the table that execution ends with. *)
Theorem msets_heap_full_put : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall t mem c (rk : Z -> nat) loc glo ev r,
    let n := ms_size mem t in
    tab_ok c t mem -> ms_cap mem t = c -> 1 <= c -> arr_fits c t ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    loc 0 = t -> ms_room mem t = false ->
    quiet_alloc uo bo ta mem glo n r ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word mem (u32 t + 8) <= 65524 ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ tab_room (c + 1) r (cmem s') /\ ms_cap (cmem s') r = 2 * c
      /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
            ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm.
  destruct (msets_heap_full_runs wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta & Ta & Runs).
  destruct (msets_heap_grow wasm cs f al dc ins cmp bal ra rb H) as (ta' & Ta' & Grow).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz t mem c rk loc glo ev r n
         HT Ecap C1 Ft Hrk Ht Hroom Hq Fp Hp100 Ht100 Hab Hcap.
  destruct (Runs uo bo tbl Hclz t mem c rk loc glo ev r HT Ecap Ft Hrk Ht Hroom Hq
              Fp Hp100 Ht100 Hab Hcap) as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov).
  destruct d as [| d]; [destruct He |].
  pose proof (Grow uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') He eq_refl s' eq_refl c) as R.
  assert (TR : tab_room c t mem) by (unfold tab_room; rewrite Ecap; split; [exact HT | split; lia]).
  cbn [cloc cmem cglo cev] in R. rewrite Ht, Ecap, Ov in R.
  specialize (R TR Ft Hroom Hans Fp Hp100 Ht100 Hab Hcap).
  destruct R as (TR' & _ & Ecap' & Fr).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sev |]. split; [exact TR' |]. split; [exact Ecap' | exact Fr].
Qed.

Print Assumptions msets_heap_full_put.

(* The allocator's run shown to be there: a class's block from the frontier. *)
Theorem msets_heap_bump_put : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists gl,
  forall uo bo tbl, clz_means uo ->
  forall t mem c (rk : Z -> nat) loc glo ev msz,
    let n := ms_size mem t in
    let sz := al_sz n in
    let p := glo gl in
    tab_ok c t mem -> ms_cap mem t = c -> 1 <= c -> arr_fits c t ->
    (forall i, 1 <= i <= c ->
       (rk (word mem (u32 t + 16 * i + 40)) < rk i)%nat /\ (rk (word mem (u32 t + 16 * i + 44)) < rk i)%nat) ->
    loc 0 = t -> ms_room mem t = false ->
    al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
    al_wrap uo p sz = false -> al_short uo msz p sz = false ->
    arr_fits (2 * c) p -> 100 <= u32 p -> 100 <= u32 t -> u32 t + 36 + 16 * (c + 1) <= u32 p ->
    word mem (u32 t + 8) <= 65524 ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [p] /\ cev s' = S (S (S ev))
      /\ tab_room (c + 1) p (cmem s') /\ ms_cap (cmem s') p = 2 * c
      /\ (forall a, ~ inblock (2 * c) p a -> ~ (u32 p <= a < u32 p + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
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
  destruct (alloc_shape_bump wasm al Ea) as (ta' & gl & Fa & Ta' & Hbump).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists gl. intros uo bo tbl Hclz t mem c rk loc glo ev msz n sz p
                    HT Ecap C1 Ft Hrk Ht Hroom Hov Hcl Hh Hwr Hsh Fp Hp100 Ht100 Hab Hcap.
  set (O1 := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => msz)).
  set (loc_a := fun i : Z => if i =? 0 then n else 0).
  destruct (Hbump uo bo O1 loc_a [] mem glo 0%nat Hov Hcl Hh Hwr Hsh (S Fa) ltac:(lia))
    as (tra & sa & Ra & Tma & Sa & _).
  apply (Put uo bo tbl Hclz t mem c rk loc glo ev p HT Ecap C1 Ft Hrk Ht Hroom); try assumption.
  - exists O1, (S Fa), (mkC loc_a [] mem glo 0%nat), tra, (ONext sa), sa, [].
    split; [exact Ra |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
    split; [exact Tma |]. split; [reflexivity | exact Sa].
  - right. exact Hab.
Qed.

Print Assumptions msets_heap_bump_put.
