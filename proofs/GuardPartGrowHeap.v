(* Almide trust spine — adding an eight-byte value to a FULL list, its calls
   of the allocator and of the routine that gives the old list up followed
   into their own runs: the state the routine ENDS in, from the state it was
   entered in.

   GuardPartGrow.v's `push8_grown` says what the memory the routine hands on
   at its last call holds -- the grown list in the allocator's block -- with
   the elements read in the memory the allocator's call left. What the
   allocator's call changes, and what the last call (the one that gives the
   old list up) changes, were not said. Here both calls are runs of their
   own trees (GuardPartHeapCalls.v), so the statement is about the memory
   the routine was entered with and the memory it ends with:

     push8_glo         the globals at the routine's call of the allocator are
                       those it was entered with.
     push8_grown_heap  the routine, from an empty stack, on a full list, in an
                       execution that follows its calls two deep, when
                         - the allocator's tree is one `alloc_writes` holds
                           of, and a run of it from the memory, the globals
                           and the size of this call comes to no call, no
                           growing of memory and no loop;
                         - the function called to give the old list up has
                           the tree of the routine that takes one from a
                           block's count (GuardPartDec.v), the function THAT
                           calls last the free routine's tree, `i32.clz`
                           means the count of leading zeros, and the old
                           list's capacity word is at most 65520;
                         - the block answered, `r`, holds the elements and
                           the value within the address space, both blocks
                           lie at 100 or above, and the new block (its header
                           and what is written of it) lies apart from the old
                           list's elements and first payload word:
                       ends at its end with `r` returned, and in the memory
                       it ENDS with the new list holds the old one's elements
                       AS THE MEMORY ENTERED HAD THEM, then the value's eight
                       bytes, its length word eight more; and NO BYTE differs
                       from the memory entered but the new block's (header,
                       elements, value), the old list's count word and first
                       payload word, and the list heads at 48..99.
     push8s_heap wasm cs
                       ONE LIST the kernel computes, per candidate: `true`
                       when `push8s_all` answers `true` AND
                       GuardPartAllocTree.v's `alloc_shape` answers `true`
                       for its allocator AND GuardPartDec.v's `dec_shape` for
                       the function it gives the old list up with.
     push8s_heap_grown `push8_grown_heap` from one row `true` of that list.
     resv_glo, resv_grown_heap, resvs_heap, resvs_heap_grown
                       the same of the routine that makes room in a list
                       (GuardPartResv.v): when it ends in a state at all (its
                       grown path has a trap on it: a shared block above the
                       floor), the new list holds the old one's elements as
                       the memory entered had them, its length word the old
                       length, and no byte differs from the memory entered
                       but the new block's header and elements, the old
                       list's count word and first payload word, and the
                       list heads.

   NOT SAID: that the allocator answers a block that lies so, or one large
   enough for what was asked (the header's capacity word is the allocator's,
   and nothing here reads it); that its run is one `alloc_writes` speaks of;
   that there is such an execution; that the routine that makes room does
   not trap. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns GuardPartInsState
  GuardPartPutSame GuardPartInsStr GuardPartAllocTree GuardPartHeapCalls GuardPartDec.
Import ListNotations.
Open Scope Z_scope.

(* ── the globals at the call of the allocator ── *)

Section Glo.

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

Lemma push8_glo : forall al cp dc f s tr o,
  run uo bo O f (push8_tree al cp dc) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  p8_full (cmem s) (cloc s 0) = true -> map cglo (calls_at tr 77) = [cglo s].
Proof.
  intros al cp dc f [loc stk mem glo ev] tr o E Hs Ho Hfull. cbn [cstk] in Hs. subst stk.
  cbn [cmem cloc cglo] in *.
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
    intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- _]; p8_norm; reflexivity.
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

Lemma resv_glo : forall al cp ex dc g f s tr o,
  run uo bo O f (resv_tree al cp ex dc g) s = (tr, o) -> cstk s = [] -> o <> OFuel ->
  rv_short (cmem s) (cloc s 0) (cloc s 1) = true -> map cglo (calls_at tr 63) = [cglo s].
Proof.
  intros al cp ex dc g f [loc stk mem glo ev] tr o E Hs Ho Hshort. cbn [cstk] in Hs. subst stk.
  cbn [cmem cloc cglo] in *.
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
    intros Ev; apply pair_equal_spec in Ev; destruct Ev as [<- _]; rv_norm; reflexivity.
  - intros _. exfalso.
    assert (X : rv_short mem (loc 0) (loc 1) = false) by exact Hc'. rewrite X in Hshort. discriminate Hshort.
Qed.

End Glo.

(* ── the push that grows, the three calls followed ── *)

Section Heap.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Theorem push8_grown_heap : forall f al cp dc ta rhod gd exd fr d Or fuel s tr o,
  trees f = Some (push8_tree al cp dc) -> trees cp = Some copy_tree -> 0 <= cp ->
  trees al = Some ta -> 0 <= al -> alloc_writes ta ->
  trees dc = Some (repos rhod (dec_tree gd exd fr)) -> 0 <= dc ->
  trees fr = Some free_tree -> 0 <= fr -> clz_means uo ->
  exec_r uo bo trees tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  let l := cloc s 0 in
  let v := cloc s 1 in
  let len := p8_len (cmem s) l in
  let r := oval Or (cev s) 0%nat in
  p8_full (cmem s) l = true ->
  (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
     cloc s0 0 = p8_newcap (cmem s) l -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
  u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
  (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
  p8_cap (cmem s) l <= 65520 ->
  o = ONext s' /\ cstk s' = [r]
  /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte (cmem s) (u32 l + 12 + i))
  /\ (forall j, 0 <= j < 8 -> mbyte (cmem s') (u32 r + 12 + u32 len + j) = (v / 256 ^ j) mod 256)
  /\ word (cmem s') (u32 r + 4) = (u32 len + 8) mod M32
  /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len + 8) -> ~ (u32 l <= a < u32 l + 4) ->
        ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof.
  intros f al cp dc ta rhod gd exd fr d Or fuel s tr o Hf Hcp Hcp0 Hal Hal0 Haw Hdc Hdc0 Hfr Hfr0 Hclz He Hs s' Hs'
         l v len r Hfull Htame Hfit Hsrc Hr100 Hl100 Hdis Hcap.
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  (* what GuardPartGrow.v says of the memory handed on at the last call *)
  pose proof (push8_grown uo bo trees tbl f al cp dc d Or fuel s tr o Hf Hcp Hcp0 He Hs s' Hs') as G.
  cbv zeta in G. fold l len r v in G.
  specialize (G Hfull Hfit Hsrc ltac:(lia)).
  destruct G as (_ & (G1 & G2 & G3 & G4) & Eo & Est).
  (* the routine's own run, and its calls *)
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & Hcalls). rewrite Hf in Ht. injection Ht as <-.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (push8_ends uo bo Or al cp dc fuel s tr o Hrun Hs s' Hs') as P.
  unfold push8_post in P. cbv zeta in P. fold l in P. rewrite Hfull in P. fold len r v in P.
  destruct P as (S1 & M1 & E1 & _ & _ & _ & S3 & M3 & E3 & _ & _ & Mf & _).
  pose proof (push8_glo uo bo Or al cp dc fuel s tr o Hrun Hs Ho Hfull) as G0.
  (* the allocator's call *)
  destruct (calls_at_one tr 77 _ _ _ _ S1 M1 G0 E1) as (y1 & I1 & Y1s & Y1m & Y1g & Y1e).
  pose proof (call_alloc uo bo trees tbl (S d) Or al ta y1 _ [] Hal Hal0 Haw Y1s
                ltac:(rewrite Y1m, Y1g; exact Htame)
                (Hcalls 77%nat al 1%nat 1%nat y1 ltac:(rewrite push8_calls; cbn [In]; tauto) I1)) as HA.
  rewrite Y1e, Y1m in HA. fold r in HA.
  (* the call that gives the old list up *)
  destruct (calls_at_one3 tr 117 _ _ _ S3 M3 E3) as (y3 & I3 & Y3s & Y3m & Y3e).
  unfold p8_cap in Hcap.
  pose proof (call_dec uo bo trees tbl d Or dc rhod gd exd fr y3 l [] Hdc Hdc0 Hfr Hfr0 Hclz Y3s
                ltac:(rewrite Y3m; rewrite (word_ext _ (cmem s) (u32 l + 8));
                      [exact Hcap | intros x Hx; rewrite G4 by lia; apply HA; lia])
                (Hcalls 117%nat dc 1%nat 0%nat y3 ltac:(rewrite push8_calls; cbn [In]; tauto) I3)) as HF.
  rewrite Y3e, Y3m in HF.
  split; [exact Eo |]. split; [exact Est |]. rewrite Mf.
  split; [| split; [| split]].
  - intros i Hi.
    transitivity (mbyte (p8_put (omem Or (S (cev s))) r len v) (u32 r + 12 + i));
      [unfold mbyte; rewrite HF by lia; reflexivity |].
    rewrite (G1 i Hi). unfold mbyte. rewrite HA by lia. reflexivity.
  - intros j Hj.
    transitivity (mbyte (p8_put (omem Or (S (cev s))) r len v) (u32 r + 12 + u32 len + j));
      [unfold mbyte; rewrite HF by lia; reflexivity | exact (G2 j Hj)].
  - rewrite (word_ext _ (p8_put (omem Or (S (cev s))) r len v) (u32 r + 4)); [exact G3 |].
    intros x Hx. apply HF; lia.
  - intros a H1 H0 H2 H3. rewrite HF by lia. rewrite G4 by lia. apply HA; lia.
Qed.

Theorem resv_grown_heap : forall f al cp ex dc g ta rhod gd exd fr d Or fuel s tr o,
  trees f = Some (resv_tree al cp ex dc g) -> trees cp = Some copy_tree -> 0 <= cp ->
  trees al = Some ta -> 0 <= al -> alloc_writes ta ->
  trees dc = Some (repos rhod (dec_tree gd exd fr)) -> 0 <= dc ->
  trees fr = Some free_tree -> 0 <= fr -> clz_means uo ->
  exec_r uo bo trees tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  let l := cloc s 0 in
  let n := cloc s 1 in
  let len := rv_len (cmem s) l in
  let r := oval Or (cev s) 0%nat in
  rv_short (cmem s) l n = true ->
  (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
     cloc s0 0 = rv_newcap (cmem s) l n -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
  u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
  (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
  rv_cap (cmem s) l <= 65520 ->
  o = ONext s' /\ cstk s' = [r]
  /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte (cmem s) (u32 l + 12 + i))
  /\ word (cmem s') (u32 r + 4) = u32 len
  /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len) -> ~ (u32 l <= a < u32 l + 4) ->
        ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof.
  intros f al cp ex dc g ta rhod gd exd fr d Or fuel s tr o Hf Hcp Hcp0 Hal Hal0 Haw Hdc Hdc0 Hfr Hfr0 Hclz He Hs s' Hs'
         l n len r Hshort Htame Hfit Hsrc Hr100 Hl100 Hdis Hcap.
  pose proof (u32_range r) as Br. pose proof (u32_range l) as Bl. pose proof (u32_range len) as Bn.
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  (* what GuardPartGrow.v says of the memory handed on after the length is written *)
  pose proof (resv_grown uo bo trees tbl f al cp ex dc g d Or fuel s tr o Hf Hcp Hcp0 He Hs Ho) as G.
  cbv zeta in G. fold l n len r in G.
  specialize (G Hshort Hfit Hsrc ltac:(lia)).
  destruct G as (G1 & G3 & G4).
  (* the routine's own run, and its calls *)
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & Hcalls). rewrite Hf in Ht. injection Ht as <-.
  pose proof (resv_ends uo bo Or al cp ex dc g fuel s tr o Hrun Hs Ho) as P.
  unfold resv_post in P. cbv zeta in P. fold l n in P. rewrite Hshort in P. fold len r in P.
  destruct P as (S1 & M1 & E1 & _ & _ & _ & Rest).
  pose proof (resv_glo uo bo Or al cp ex dc g fuel s tr o Hrun Hs Ho Hshort) as G0.
  (* the allocator's call *)
  destruct (calls_at_one tr 63 _ _ _ _ S1 M1 G0 E1) as (y1 & I1 & Y1s & Y1m & Y1g & Y1e).
  pose proof (call_alloc uo bo trees tbl (S d) Or al ta y1 _ [] Hal Hal0 Haw Y1s
                ltac:(rewrite Y1m, Y1g; exact Htame)
                (Hcalls 63%nat al 1%nat 1%nat y1 ltac:(rewrite resv_calls; cbn [In]; tauto) I1)) as HA.
  rewrite Y1e, Y1m in HA. fold r in HA.
  (* it ends in a state: the old list was given up *)
  set (M2 := mstore (omem Or (S (cev s))) 4 (u32 r + 4) len) in *.
  assert (Give : rv_giveup Or l r M2 (cev s) tr o).
  { destruct (rv_below (oglo Or (S (cev s))) g l); [exact Rest |].
    destruct (rv_shared M2 l); [| exact Rest].
    destruct Rest as (_ & _ & _ & _ & Eo). subst o. destruct Hs'. }
  destruct Give as (_ & S4 & M4 & E4 & s1 & Eo & Est & Mf & _).
  subst o. cbn [outst] in Hs'. subst s1.
  (* the call that gives the old list up *)
  destruct (calls_at_one3 tr 112 _ _ _ S4 M4 E4) as (y3 & I3 & Y3s & Y3m & Y3e).
  unfold rv_cap in Hcap.
  pose proof (call_dec uo bo trees tbl d Or dc rhod gd exd fr y3 l [] Hdc Hdc0 Hfr Hfr0 Hclz Y3s
                ltac:(rewrite Y3m; rewrite (word_ext _ (cmem s) (u32 l + 8));
                      [exact Hcap | intros x Hx; rewrite G4 by lia; apply HA; lia])
                (Hcalls 112%nat dc 1%nat 0%nat y3 ltac:(rewrite resv_calls; cbn [In]; tauto) I3)) as HF.
  rewrite Y3e, Y3m in HF.
  split; [reflexivity |]. split; [exact Est |]. rewrite Mf.
  split; [| split].
  - intros i Hi.
    transitivity (mbyte M2 (u32 r + 12 + i)); [unfold mbyte; rewrite HF by lia; reflexivity |].
    rewrite (G1 i Hi). unfold mbyte. rewrite HA by lia. reflexivity.
  - rewrite (word_ext _ M2 (u32 r + 4)); [exact G3 |].
    intros x Hx. apply HF; lia.
  - intros a H1 H0 H2 H3. rewrite HF by lia. rewrite G4 by lia. apply HA; lia.
Qed.

End Heap.

Print Assumptions push8_glo.
Print Assumptions push8_grown_heap.
Print Assumptions resv_grown_heap.

(* ══ ONE LIST ══════════════════════════════════════════════════════════ *)

Definition push8s_heap (wasm : list Z) (cs : list pcand8) : list (pcand8 * bool) :=
  map (fun c => match c with
                | (f, al, cp, dc) =>
                    (c, one_b (push8s_all wasm [c]) && alloc_shape (module_trees wasm) al
                        && dec_shape (module_trees wasm) dc)
                end) cs.

Theorem push8s_heap_grown : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let l := cloc s 0 in
    let v := cloc s 1 in
    let len := p8_len (cmem s) l in
    let r := oval Or (cev s) 0%nat in
    p8_full (cmem s) l = true ->
    (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
       cloc s0 0 = p8_newcap (cmem s) l -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
    u32 r + 12 + u32 len + 8 <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len + 8 <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    p8_cap (cmem s) l <= 65520 ->
    o = ONext s' /\ cstk s' = [r]
    /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte (cmem s) (u32 l + 12 + i))
    /\ (forall j, 0 <= j < 8 -> mbyte (cmem s') (u32 r + 12 + u32 len + j) = (v / 256 ^ j) mod 256)
    /\ word (cmem s') (u32 r + 4) = (u32 len + 8) mod M32
    /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len + 8) -> ~ (u32 l <= a < u32 l + 4) ->
          ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof.
  intros wasm cs f al cp dc H. unfold push8s_heap in H.
  apply in_map_iff in H. destruct H as ([[[f' al'] cp'] dc'] & E & _).
  injection E as -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E2]. apply andb_true_iff in E. destruct E as [E1 Ea].
  destruct (alloc_shape_at wasm al Ea) as (A0 & ta & Ta & Aw).
  destruct (dec_shape_at wasm dc E2) as (D0 & rhod & gd & exd & fr & Td & F0 & Tf).
  assert (Hw : In ((f, al, cp, dc), true) (push8s_all wasm [(f, al, cp, dc)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold push8s_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([[[f' al'] cp'] dc'] & E & _).
  injection E as -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E3 E4].
  destruct (tab_at wasm f _ E3) as [_ T1]. destruct (tab_at wasm cp _ E4) as [Hc0 T2].
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz d Or fuel s tr o He Hs s' Hs'.
  exact (push8_grown_heap uo bo (tab (module_trees wasm)) tbl f al cp dc ta rhod gd exd fr d Or fuel s tr o
           T1 T2 Hc0 Ta A0 Aw Td D0 Tf F0 Hclz He Hs s' Hs').
Qed.

Print Assumptions push8s_heap_grown.

Definition resvs_heap (wasm : list Z) (cs : list rcand) : list (rcand * bool) :=
  map (fun c => match c with
                | (f, al, cp, ex, dc, g) =>
                    (c, one_b (resvs_all wasm [c]) && alloc_shape (module_trees wasm) al
                        && dec_shape (module_trees wasm) dc)
                end) cs.

Theorem resvs_heap_grown : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S (S d)) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    let l := cloc s 0 in
    let n := cloc s 1 in
    let len := rv_len (cmem s) l in
    let r := oval Or (cev s) 0%nat in
    rv_short (cmem s) l n = true ->
    (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
       cloc s0 0 = rv_newcap (cmem s) l n -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
    u32 r + 12 + u32 len <= M32 -> u32 l + 12 + u32 len < M32 -> 100 <= u32 r -> 100 <= u32 l ->
    (u32 r + 12 + u32 len <= u32 l \/ (u32 l + 12 + u32 len <= u32 r /\ u32 l + 16 <= u32 r)) ->
    rv_cap (cmem s) l <= 65520 ->
    o = ONext s' /\ cstk s' = [r]
    /\ (forall i, 0 <= i < u32 len -> mbyte (cmem s') (u32 r + 12 + i) = mbyte (cmem s) (u32 l + 12 + i))
    /\ word (cmem s') (u32 r + 4) = u32 len
    /\ (forall a, ~ (u32 r <= a < u32 r + 12 + u32 len) -> ~ (u32 l <= a < u32 l + 4) ->
          ~ (u32 l + 12 <= a < u32 l + 16) -> ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof.
  intros wasm cs f al cp ex dc g H. unfold resvs_heap in H.
  apply in_map_iff in H. destruct H as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
  injection E as -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E E2]. apply andb_true_iff in E. destruct E as [E1 Ea].
  destruct (alloc_shape_at wasm al Ea) as (A0 & ta & Ta & Aw).
  destruct (dec_shape_at wasm dc E2) as (D0 & rhod & gd & exd & fr & Td & F0 & Tf).
  assert (Hw : In ((f, al, cp, ex, dc, g), true) (resvs_all wasm [(f, al, cp, ex, dc, g)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold resvs_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _).
  injection E as -> -> -> -> -> -> E.
  apply andb_true_iff in E. destruct E as [E3 E4].
  destruct (tab_at wasm f _ E3) as [_ T1]. destruct (tab_at wasm cp _ E4) as [Hc0 T2].
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz d Or fuel s tr o He Hs s' Hs'.
  exact (resv_grown_heap uo bo (tab (module_trees wasm)) tbl f al cp ex dc g ta rhod gd exd fr d Or fuel s tr o
           T1 T2 Hc0 Ta A0 Aw Td D0 Tf F0 Hclz He Hs s' Hs').
Qed.

Print Assumptions resvs_heap_grown.
