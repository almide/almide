(* GuardPartBoundedOwn.v -- IN A MEMORY OF pg PAGES, NO STORE OF THE
   FUNCTION'S OWN TREE IS PAST THE END.

   GuardPartEnd.v's `own_wide_pages` and `own_ref_pages` compare two numbers
   of the model: at every store of the function's own tree, the last byte
   written lies under the bytes of `pg` pages. The model's memory has no end,
   so that was not yet a statement about a trap.

   GuardPartBounded.v defines the module's execution in a memory that ends
   (`mfunb`: an access past the end traps). HERE, of that execution:

     own_wide_inside   under the premises of `own_wide_pages`, in a memory
                       that has at least `pg` pages throughout, every store
                       of the function's own tree the bounded execution comes
                       to is in memory.
     own_ref_inside    the same of the shape with an entry condition, under
                       the premises of `own_ref_pages`.

   By `bnode`'s definition an instruction that is not control traps for the
   end of memory exactly when it is not `in_mem`: so the bounded execution
   does not trap for that reason AT A STORE OF THE FUNCTION'S OWN TREE.

   NOT SAID:
   - anything of a LOAD of the function's tree, of `memory.copy` and
     `memory.fill`, or of the instructions of a CALLED function (the
     allocator's own stores among them): the bounded execution may trap
     there. `mfunb_cut` says only that it is then the unbounded execution cut
     off at one of its events.
   - that the bounded execution ENDS IN A STATE. The premises are of the
     UNBOUNDED execution (it ends in a state `sf`); the bounded one is that
     execution whole, or cut off in a trap that is not at an own store.
   - that an engine's memory has `pg` pages. `Sz` is told; the premise is
     that it is at least the bytes of `pg` pages at every point of this
     function's execution (an engine's memory does not shrink, so it is
     enough that it has them at entry -- which this file does not prove of
     an engine).
   - the premises of `own_wide_pages` / `own_ref_pages` themselves (the
     frontier within `pg` pages at entry, the allocator's own test at each
     call that takes a block at the frontier, the entry condition). *)
From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartAllocRuns GuardPartModBack
  GuardPartModMono GuardPartHeap GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapSeq GuardPartInc
  GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail
  GuardPartTrailWide GuardPartTrailRef GuardPartWithin GuardPartAllocEnd GuardPartEnd GuardPartBounded.
Import ListNotations.
Open Scope Z_scope.

(* A store whose last byte is under `e` whenever it has its two operands and a
   width is in a memory of `e` bytes. *)
Lemma store_in_mem : forall e ops ofss ys,
  (forall ws vs ads rests, width ops = Some ws -> cstk ys = vs :: ads :: rests -> u32 ads + ofss + ws <= e) ->
  in_mem e (QStore ops ofss) ys = true.
Proof.
  intros e ops ofss ys H. unfold in_mem.
  destruct (cstk ys) as [|vs [|ads rests]] eqn:Ey; try reflexivity.
  destruct (width ops) as [ws|] eqn:Ew; [| reflexivity].
  apply Z.leb_le. apply (H ws vs ads rests); first [assumption | reflexivity].
Qed.

Theorem own_wide_inside : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall f n want, In (f, n, want) asks ->
  forall ta gl tf k,
    tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
    alloc_shape (module_trees wasm) al = true ->
    tab (module_trees wasm) f = Some tf ->
    own_wide al gl (reads_upto (module_trees wasm) k) ta tf want = true ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall d fuel path s tr o sf os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel path f s = Some (tr, o) -> outst o sf ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_ok uo Env gl path (cev y) (cmem y) (cglo y) n0) ->
  forall pg, u32 (cglo s gl) <= u32 (shl32 pg 16) ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_head uo (cmem y) (al_sz n0) = 0 -> al_short uo pg (cglo y gl) (al_sz n0) = false) ->
  (* the same function entered in the same state, in a memory that has at
     least `pg` pages at every point of its execution *)
  forall Sz, (forall j, u32 (shl32 pg 16) <= Sz path j) ->
  forall tb ob,
    mfunb uo bo (tab (module_trees wasm)) tbl Env Tgt Sz (S d) fuel path f s = Some (tb, ob) ->
    forall qs ys ops ofss, In (qs, ys) tb -> In (qs, QStore ops ofss) (plains tf) ->
      in_mem (Sz path (cev ys)) (QStore ops ofss) ys = true.
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B mem glo os L F W
         d fuel path s tr o sf os1 Hc Em Hsf Hroom pg HE0 Hshort Sz HSz tb ob Eb qs ys ops ofss Hys Hqs.
  destruct (own_wide_pages wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B
              mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom pg HE0 Hshort) as [_ Hst].
  pose proof (mfunb_events _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ Eb Em (qs, ys) Hys) as Hys'.
  apply store_in_mem. intros ws vs ads rests Ew Ey.
  destruct (Hst qs ys ops ofss ws vs ads rests Hys' Hqs Ew Ey) as [_ Hle].
  pose proof (HSz (cev ys)) as Hsz. lia.
Qed.

Theorem own_ref_inside : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall f n want, In (f, n, want) asks ->
  forall ta gl tf k ics argw,
    tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
    alloc_shape (module_trees wasm) al = true ->
    tab (module_trees wasm) f = Some tf ->
    forallb (inc_shape (module_trees wasm)) ics = true ->
    targs_ok (tab (module_trees wasm)) al K Sm f n argw = true ->
    own_ref al gl (reads_upto (module_trees wasm) k) ics ta tf want argw = true ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall d fuel path s tr o sf os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel path f s = Some (tr, o) -> outst o sf ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_ok uo Env gl path (cev y) (cmem y) (cglo y) n0) ->
    (forall q l i, In (q, 0%nat, l) argw -> In (SParam i) l ->
       exists o0, In o0 os1 /\ olive o0 = true /\ optr o0 = cloc s (Z.of_nat i)) ->
    (forall q x y v rest, In (q, x, 1%nat, 0%nat) (calls tf) -> In x ics -> In (q, y) tr -> cstk y = v :: rest ->
       word (cmem y) (u32 v) < 4294967295) ->
  forall pg, u32 (cglo s gl) <= u32 (shl32 pg 16) ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_head uo (cmem y) (al_sz n0) = 0 -> al_short uo pg (cglo y gl) (al_sz n0) = false) ->
  forall Sz, (forall j, u32 (shl32 pg 16) <= Sz path j) ->
  forall tb ob,
    mfunb uo bo (tab (module_trees wasm)) tbl Env Tgt Sz (S d) fuel path f s = Some (tb, ob) ->
    forall qs ys ops ofss, In (qs, ys) tb -> In (qs, QStore ops ofss) (plains tf) ->
      in_mem (Sz path (cev ys)) (QStore ops ofss) ys = true.
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo tbl Env Tgt Hclz
         B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hword pg HE0 Hshort Sz HSz tb ob Eb
         qs ys ops ofss Hys Hqs.
  destruct (own_ref_pages wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo
              tbl Env Tgt Hclz B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hword pg HE0 Hshort)
    as [_ Hst].
  pose proof (mfunb_events _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ Eb Em (qs, ys) Hys) as Hys'.
  apply store_in_mem. intros ws vs ads rests Ew Ey.
  destruct (Hst qs ys ops ofss ws vs ads rests Hys' Hqs Ew Ey) as [_ Hle].
  pose proof (HSz (cev ys)) as Hsz. lia.
Qed.

Print Assumptions own_wide_inside.
Print Assumptions own_ref_inside.
