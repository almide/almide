(* Almide trust spine — joining two strings, the call for the result's block
   followed into the allocator's own run: the memory the routine ENDS with,
   from the memory it was entered with.

   GuardPartConcat.v's `concat_ends` says what the routine leaves in the
   memory THE CALL LEFT: the function called may return anything and change
   anything, and the two strings' bytes are read in what it left. Here the
   call is a run of the allocator's own tree (GuardPartHeapCalls.v's
   `call_alloc`):

     concat_call     a run of the routine that ends in a state comes to its
                     call once the two lengths are read: the size asked on
                     the stack, memory, the globals and the count of calls as
                     the routine was entered.
     concat_heap     the routine, from an empty stack, in an execution that
                     follows its call, when the function called has a tree
                     `alloc_writes` holds of, a run of it from the memory,
                     the globals and the size of this call comes to no call,
                     no growing of memory and no loop, the two strings lie at
                     100 or above, and the block answered -- its header and
                     the bytes written -- lies in the address space apart
                     from the two strings' bytes:
                     ends at its end with the block returned, and in the
                     memory it ENDS with the block holds the first string's
                     bytes and then the second's AS THE MEMORY ENTERED HAD
                     THEM; NO BYTE differs from the memory entered but the
                     block's (header and bytes) and the list heads at 48..99.
     concats_heap wasm fs
                     ONE LIST the kernel computes, per candidate (the routine
                     and the function it calls): `true` when `concats_all`
                     answers `true` AND GuardPartAllocTree.v's `alloc_shape`
                     answers `true` for the function called.
     concats_heap_joined
                     `concat_heap` from one row `true` of that list.

   NOT SAID: that the block answered is free or as large as the size asked;
   that the allocator's run is one `alloc_writes` speaks of; what the header
   holds (the length word is the allocator's to write: nothing here reads
   it); that there is such an execution. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat
  GuardPartRot GuardPartEval GuardPartBal GuardPartRepos GuardPartBalExec GuardPartIns GuardPartPush8
  GuardPartMSet GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow
  GuardPartInsWhole GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns
  GuardPartPutRuns GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartAllocTree GuardPartHeapCalls.
Import ListNotations.
Open Scope Z_scope.

Lemma concat_calls : forall c, calls (concat_tree c) = [(35%nat, c, 1%nat, 1%nat)].
Proof. reflexivity. Qed.

Section Heap.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

Lemma concat_call : forall O c f s tr o,
  run uo bo O f (concat_tree c) s = (tr, o) -> cstk s = [] ->
  forall s', outst o s' ->
  exists y, In (35%nat, y) tr /\ cstk y = [asked (cloc s) (cmem s)] /\ cmem y = cmem s /\ cglo y = cglo s
            /\ cev y = cev s.
Proof.
  intros O c f [loc stk mem glo ev] tr o E Hs s' Hs'. cbn [cstk] in Hs. subst stk.
  unfold concat_tree in E.
  destruct (run_seg uo bo O segH _ f _ tr o E) as [[_ [-> | ->]] | (sH & fH & t1 & t2 & Hp & _ & Hr & -> & _)];
    try (destruct Hs').
  rewrite segH_steps in Hp. injection Hp as <-.
  destruct fH as [|fH]; [cbn [run] in Hr; injection Hr as _ <-; destruct Hs' |].
  exists (mkC (locH loc mem) [asked loc mem] mem glo ev).
  split; [apply in_or_app; right; exact (run_head uo bo O fH _ _ _ _ _ Hr) |].
  repeat split.
Qed.

Variable trees : Z -> option (list node).
Variable tbl : list Z.

Theorem concat_heap : forall fm c ta d Or fuel s tr o,
  trees fm = Some (concat_tree c) -> trees c = Some ta -> 0 <= c -> alloc_writes ta ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  let a := u32 (cloc s 0) in
  let b := u32 (cloc s 1) in
  let la := u32 (len_a (cloc s) (cmem s)) in
  let lb := u32 (len_b (cloc s) (cmem s)) in
  let r := u32 (oval Or (cev s) 0) in
  (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
     cloc s0 0 = asked (cloc s) (cmem s) -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
  a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 -> 100 <= a -> 100 <= b ->
  (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r) ->
  (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r) ->
  forall s', outst o s' ->
    cstk s' = [oval Or (cev s) 0] /\ o = ONext s'
    /\ (forall i, 0 <= i < la -> mbyte (cmem s') (r + 12 + i) = mbyte (cmem s) (a + 12 + i))
    /\ (forall i, 0 <= i < lb -> mbyte (cmem s') (r + 12 + la + i) = mbyte (cmem s) (b + 12 + i))
    /\ (forall y, ~ (r <= y < r + 12 + la + lb) -> ~ (48 <= y < 100) -> cmem s' y = cmem s y).
Proof.
  intros fm c ta d Or fuel s tr o Hf Hal Hal0 Haw He Hs a b la lb r Htame Ha Hb Hr Ha100 Hb100 HapA HapB s' Hs'.
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & Hcalls). rewrite Hf in Ht. injection Ht as <-.
  destruct (concat_ends uo bo Or c fuel s tr o Hrun Hs a b la lb r eq_refl eq_refl eq_refl eq_refl eq_refl
              Ha Hb Hr ltac:(lia) ltac:(lia) s' Hs') as ((J1 & J2 & J3) & Hstk & Eo).
  destruct (concat_call Or c fuel s tr o Hrun Hs s' Hs') as (y1 & I1 & Y1s & Y1m & Y1g & Y1e).
  pose proof (call_alloc uo bo trees tbl d Or c ta y1 _ [] Hal Hal0 Haw Y1s
                ltac:(rewrite Y1m, Y1g; exact Htame)
                (Hcalls 35%nat c 1%nat 1%nat y1 ltac:(rewrite concat_calls; cbn [In]; tauto) I1)) as HA.
  rewrite Y1e, Y1m in HA. fold r in HA.
  assert (Bla : 0 <= la) by (unfold la; apply u32_range).
  assert (Blb : 0 <= lb) by (unfold lb; apply u32_range).
  split; [exact Hstk |]. split; [exact Eo |]. split; [| split].
  - intros i Hi. rewrite (J1 i Hi). unfold mbyte. rewrite HA by lia. reflexivity.
  - intros i Hi. rewrite (J2 i Hi). unfold mbyte. rewrite HA by lia. reflexivity.
  - intros y H1 H2. rewrite J3 by lia. apply HA; lia.
Qed.

End Heap.

Print Assumptions concat_call.
Print Assumptions concat_heap.

(* ══ ONE LIST ══════════════════════════════════════════════════════════ *)

Definition concats_heap (wasm : list Z) (fs : list (Z * Z)) : list (Z * Z * bool) :=
  map (fun fc => (fst fc, snd fc, one_b (concats_all wasm [fc]) && alloc_shape (module_trees wasm) (snd fc))) fs.

Theorem concats_heap_joined : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  exists ta, tab (module_trees wasm) c = Some ta /\
  forall uo bo tbl d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    let a := u32 (cloc s 0) in
    let b := u32 (cloc s 1) in
    let la := u32 (len_a (cloc s) (cmem s)) in
    let lb := u32 (len_b (cloc s) (cmem s)) in
    let r := u32 (oval Or (cev s) 0) in
    (forall O' fuel' s0 tr0 o0, run uo bo O' fuel' ta s0 = (tr0, o0) -> cmem s0 = cmem s -> cglo s0 = cglo s ->
       cloc s0 0 = asked (cloc s) (cmem s) -> forall q y, In (q, y) tr0 -> ~ In q (wild ta)) ->
    a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 -> 100 <= a -> 100 <= b ->
    (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r) ->
    (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r) ->
    forall s', outst o s' ->
      cstk s' = [oval Or (cev s) 0] /\ o = ONext s'
      /\ (forall i, 0 <= i < la -> mbyte (cmem s') (r + 12 + i) = mbyte (cmem s) (a + 12 + i))
      /\ (forall i, 0 <= i < lb -> mbyte (cmem s') (r + 12 + la + i) = mbyte (cmem s) (b + 12 + i))
      /\ (forall y, ~ (r <= y < r + 12 + la + lb) -> ~ (48 <= y < 100) -> cmem s' y = cmem s y).
Proof.
  intros wasm fs f c H. unfold concats_heap in H.
  apply in_map_iff in H. destruct H as ([f' c'] & E & _). cbn [fst snd] in E. injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 E2].
  destruct (alloc_shape_at wasm c E2) as (A0 & ta & Ta & Aw).
  assert (T1 : tab (module_trees wasm) f = Some (concat_tree c)).
  { unfold concats_all in E1. cbv zeta in E1. cbn [map fst snd one_b] in E1.
    destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E1].
    apply tree_eqb_eq in E1. subst t. reflexivity. }
  exists ta. split; [exact Ta |].
  intros uo bo tbl d Or fuel s tr o He Hs.
  exact (concat_heap uo bo (tab (module_trees wasm)) tbl f c ta d Or fuel s tr o T1 Ta A0 Aw He Hs).
Qed.

Print Assumptions concats_heap_joined.
