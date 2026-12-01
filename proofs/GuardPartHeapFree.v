(* Almide trust spine — a block FREED BY A DIRECT CALL of the free routine, on
   a heap in the invariant.

   GuardPartHeapDrop.v follows the routine that takes one from a block's count
   and calls the free routine at zero. Code also calls the free routine BY
   ITSELF: where the compiler closes a window of a region it frees the block
   it kept the window's state in, and no count is read. Here that call is a
   theorem of the module's bytes:

     free_shape        the kernel's check of a function index: its tree IS
                       the free routine's (GuardFreeRun.v's `free_tree`,
                       compared node by node).
     module_free_heap  of a module's function `free_shape` answers `true`
                       for, called on a LIVE block of a heap in
                       GuardPartHeap.v's invariant: with fuel enough the
                       module's own execution (GuardPartModExec.v's `mfun`)
                       ends in a state, the globals as they were, the memory
                       the one GuardPartHeap.v names (`free_mem`: the word at
                       the block's +12 and its class's head, nothing else),
                       and the heap in the invariant with that block NO
                       LONGER LIVE and first on its class's free list.
     module_free_frame what that leaves alone: every byte of every OTHER live
                       block, every byte under the heap's base but the
                       thirteen heads, and every byte at or above the
                       frontier.
     heap_forget       THE FREE LISTS FORGOTTEN: with the thirteen heads set
                       to zero and every byte from the base up to the frontier
                       as it was, the heap is in the invariant with the same
                       live blocks and NO free block. The blocks that were
                       free are no blocks after (the allocator hands none of
                       them out). What the compiler's window of a region does
                       when it opens.

   NOT SAID: that nobody else holds the block (the routine reads no count: a
   block freed while another reference to it lives is freed all the same --
   the heap stays in the invariant, and what the other holder then reads is no
   statement here); a block past the thirteen classes (the large list's
   path); a pointer that is no live block's (the capacity word is read as it
   stands). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartPutFullRuns
  GuardPartGrowRuns GuardPartAsks GuardPartDecEnd GuardPartModExec GuardPartModBack GuardPartModMono
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictFull GuardPartStrictGrow GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapGrow GuardPartHeapDrop.
Import ListNotations.
Open Scope Z_scope.

Definition free_shape (MT : list (Z * list node)) (fr : Z) : bool :=
  (0 <=? fr) && match tab MT fr with Some t => tree_eqb t free_tree | None => false end.

(* The free routine's tree calls nothing and asks the environment nothing. *)
Lemma calls_free_tree : calls free_tree = [].
Proof. reflexivity. Qed.

Lemma oposs_free_tree : oposs free_tree = [].
Proof. reflexivity. Qed.

Theorem module_free_heap : forall wasm fr,
  free_shape (module_trees wasm) fr = true ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F cl p path loc mem glo ev,
    heap_inv B L F mem p -> L (u32 (loc 0), cl) ->
    exists tr o s' Fu,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1 fuel path fr (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cglo s' = glo
      /\ cmem s' = free_mem mem (u32 (loc 0)) cl (loc 0)
      /\ heap_inv B (fun x => L x /\ x <> (u32 (loc 0), cl)) (fset F cl (u32 (loc 0) :: F cl)) (cmem s') p.
Proof.
  intros wasm fr Hf uo bo tbl Env Tgt Hclz B L F cl p path loc mem glo ev Inv Hl.
  destruct (tab_at wasm fr free_tree Hf) as [F0 Tf].
  destruct (free_step_heap uo B L F mem p (loc 0) cl Hclz Inv Hl) as (Etiny & Inv' & Ecw & Hc).
  destruct (fr_mem_is uo mem (loc 0) cl Hclz Hc Ecw) as [_ Efm].
  pose proof (bsz_range cl Hc) as Bc.
  assert (Hcap : mle mem 4 (u32 (loc 0) + 8) <= 65524).
  { change (mle mem 4 (u32 (loc 0) + 8)) with (word mem (u32 (loc 0) + 8)). rewrite Ecw. lia. }
  destruct (free_small_runs uo bo (Env path) loc [] mem glo ev Hclz Hcap (S (wts free_tree)) (Nat.lt_succ_diag_r _))
    as (tr & o & s' & Hrun & Ho & Em & Eg & _).
  rewrite Etiny in Em.
  assert (Ex : exec_s uo bo (tab (module_trees wasm)) Env 1 path fr (Env path) (S (wts free_tree))
                 (mkC loc [] mem glo ev) tr o).
  { cbn [exec_s]. exists free_tree. split; [exact Tf |]. split; [exact Hrun |]. split.
    - intros q y _ Hq. rewrite oposs_free_tree in Hq. destruct Hq.
    - intros q x np nr y Hq. rewrite calls_free_tree in Hq. destruct Hq. }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1%nat path fr _ _ _ tr o s' Ex Ho) as (Fu & HF).
  exists tr, o, s', Fu.
  split; [exact HF |]. split; [exact (outst_ends o s' Ho) |]. split; [exact Eg |].
  split; [rewrite Em; exact Efm |]. rewrite Em. exact Inv'.
Qed.

(* What the freed memory leaves alone. *)
Lemma module_free_frame : forall B L F m p l cl,
  heap_inv B L F m p -> L (u32 l, cl) ->
  (forall b a, L b -> b <> (u32 l, cl) -> fst b <= a < bend b -> free_mem m (u32 l) cl l a = m a)
  /\ (forall x, x < B -> ~ (48 <= x < 100) -> free_mem m (u32 l) cl l x = m x)
  /\ (forall x, p <= x -> free_mem m (u32 l) cl l x = m x).
Proof.
  intros B L F m p l cl Inv Hl.
  pose proof Inv as (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap).
  destruct (Hin (u32 l, cl) (or_introl Hl)) as (Hc & Bl & El). unfold bend in El. cbn [fst snd] in Hc, Bl, El.
  pose proof (bsz_range cl Hc) as Bc.
  split; [| split].
  - intros b a Hb Nb Ha.
    destruct (Hin b (or_introl Hb)) as (Cb & Bb & Eb). pose proof (bsz_range (snd b) Cb) as Sb.
    destruct (Hoff b (u32 l, cl) (or_introl Hb) (or_introl Hl)) as [E | O]; [contradiction |].
    unfold off, bend in O, Ha, Eb. cbn [fst snd] in O.
    unfold free_mem, hslot. rewrite stored_out by lia. apply stored_out. lia.
  - intros x Hx Nh. unfold free_mem, hslot. rewrite stored_out by lia. apply stored_out. lia.
  - intros x Hx. unfold free_mem, hslot. rewrite stored_out by lia. apply stored_out. lia.
Qed.

(* The free lists forgotten. *)
Lemma heap_forget : forall B L F m m' p,
  heap_inv B L F m p ->
  (forall c, 0 <= c < 13 -> word m' (hslot c) = 0) ->
  (forall x, B <= x < p -> m' x = m x) ->
  heap_inv B L (fun _ => []) m' p.
Proof.
  intros B L F m m' p (HB & Hp1 & Hp2 & Hin & Hoff & Hlf & Hch & Hcap) Hz Hk.
  assert (Sub : forall b, occ L (fun _ => []) b -> occ L F b).
  { intros b [Hl | [_ []]]. left. exact Hl. }
  split; [exact HB |]. split; [exact Hp1 |]. split; [exact Hp2 |].
  split; [intros b Hb; exact (Hin b (Sub b Hb)) |].
  split; [intros b b' Hb Hb'; exact (Hoff b b' (Sub b Hb) (Sub b' Hb')) |].
  split; [intros b _ [_ []] |].
  split; [intros c Hc; split; [constructor | cbn [chain]; exact (Hz c Hc)] |].
  intros b Hl. destruct (Hin b (or_introl Hl)) as (Hc & Bb & Eb). pose proof (bsz_range _ Hc) as Sb.
  unfold bend in Eb.
  rewrite (word_ext m' m (fst b + 8)); [exact (Hcap b Hl) | intros x Hx; apply Hk; lia].
Qed.

(* What the check reads: the index names a tree, and the tree compares equal
   to the free routine's. *)
Lemma free_shape_reads : forall MT fr,
  free_shape MT fr = true -> 0 <= fr /\ exists t, tab MT fr = Some t /\ tree_eqb t free_tree = true.
Proof.
  intros MT fr H. unfold free_shape in H. apply andb_prop in H. destruct H as [H0 H1].
  split; [apply Z.leb_le; exact H0 |].
  destruct (tab MT fr) as [t|]; [| discriminate H1]. exists t. split; [reflexivity | exact H1].
Qed.

Print Assumptions module_free_heap.
Print Assumptions module_free_frame.
Print Assumptions heap_forget.
Print Assumptions free_shape_reads.
