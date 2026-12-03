(* GuardPartEnd.v -- THE STORES OF A FUNCTION OF THE WIDER SHAPE LIE WITHIN
   THE MEMORY THE ALLOCATOR WAS TOLD OF.

   The reference run's memory is every address. GuardPartWithin.v's
   `own_wide_within` says the stores of a function of the wider shape lie
   under the frontier its execution ENDS with -- a number of the model's
   state; that it is within a memory of some size, it left to a computation
   per execution (GuardPartWithinRun.v). Here it is a theorem, under the
   allocator's own premise:

     alloc_frontier   the module's own execution of its allocator, from a
                      heap in the invariant under the allocator's premises,
                      leaves the frontier's global as it was, or -- the size
                      class's list empty -- at `al_end`, the old frontier
                      plus the block (GuardPartAllocEnd.v's
                      `alloc_heap_run_e`, of the execution `mfun` runs).
     short_end        `al_short uo pg p sz = false` (the allocator's own test
                      of the pages `pg` it reads of `memory.size`: the block
                      at the frontier fits them) is
                      `u32 (al_end uo p sz) <= u32 (shl32 pg 16)`.
     own_wide_end     under the premises of `own_wide_chain`, with a bound
                      `E` the frontier is at or under when the function is
                      entered, and AT EACH CALL OF THE ALLOCATOR by the tree
                      where the size class's list is empty, the block's end
                      `al_end` at or under `E`:
                          u32 (cglo sf gl) <= E                    (the end)
                          B + 12 <= u32 a + ofs
                          u32 a + ofs + w <= E      (every store of the tree)
     own_wide_pages   the same with `E` the bytes of `pg` pages -- SO UNDER
                      THE SAME PREMISE ON THE ENTRY STATE, the frontier at or
                      under the bytes of `pg` pages when the function is
                      entered (`u32 (cglo s gl) <= u32 (shl32 pg 16)`) -- and
                      the premise at each such call the allocator's own test,
                      `al_short uo pg ... = false`, OF THAT `pg`: every store
                      of the function's own tree writes within `pg` pages.
                      `pg` is any number the test holds of at each such call;
                      the theorem does not ask that the environment answered
                      it. When the environment answers `pg` at each of those
                      calls, the premise is the allocator's own (`al_room`'s
                      first case).
     own_ref_end, own_ref_pages
                      the two of GuardPartTrailRef.v's shape with a condition
                      on the entry state (`own_ref`), under `own_ref_chain`'s
                      premises: the routine that takes a reference leaves the
                      globals as they were (`inc_keeps_glo`).

   NOT SAID. That an engine's memory has `pg` pages (the model has no size of
   memory: `pg` is a number the premise is asked of -- what the environment
   answers `memory.size`, in the case the premise is the allocator's own; an
   engine's answer is its memory's size, and the tests of
   scripts/probe-mod-follow.sh are what put the two side by side); anything of an execution where the
   allocator GROWS memory (`al_room`'s second case: the premise here is the
   first case at every call that takes a block at the frontier); anything of
   a LOAD; of a store by a called function (the shape's callees only read);
   everything GuardPartWithin.v does not say. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartAllocRuns GuardPartModBack
  GuardPartModMono GuardPartHeap GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapSeq GuardPartInc
  GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail
  GuardPartTrailWide GuardPartTrailRef GuardPartWithin GuardPartAllocEnd.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE FRONTIER AFTER A CALL OF THE ALLOCATOR ═════════════════════════ *)

Lemma alloc_frontier : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
  alloc_shape (module_trees wasm) al = true ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L1 F1 mem1 glo1 path e n s',
    heap_inv B L1 F1 mem1 (u32 (glo1 gl)) ->
    ends uo bo wasm tbl Env Tgt al (floc 1 [n]) mem1 glo1 s' (e :: path) 0%nat ->
    al_ok uo Env gl path e mem1 glo1 n ->
    cglo s' gl = glo1 gl
    \/ (al_head uo mem1 (al_sz n) = 0 /\ cglo s' gl = al_end uo (glo1 gl) (al_sz n)).
Proof.
  intros wasm al ta gl Ta Hgl Hsh uo bo tbl Env Tgt Hclz B L1 F1 mem1 glo1 path e n s' Inv He Hal.
  destruct (alloc_heap_run_e wasm al Hsh) as (ta' & gl' & Ta' & Hgl' & Hrun).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as Egl. subst gl'.
  assert (Eta : ta' = ta) by (rewrite Ta in Ta'; injection Ta' as E; symmetry; exact E). subst ta'.
  destruct Hal as (Hov & Hcl & Hrm).
  destruct (Hrun uo bo (Env (e :: path)) B L1 F1 mem1 glo1 n Hclz Inv Hov Hcl Hrm)
    as (c & r' & A & gA & F' & Hto & _ & _ & _ & _ & _ & _ & _ & _ & _ & _ & _ & _ & Hend).
  destruct Hto as (fuel & tra & oa & sa & rest' & Ra & Tm & Out & Sa & EA & EgA & Fr).
  assert (He' : exec_s uo bo (tab (module_trees wasm)) Env 1 (e :: path) al (Env (e :: path)) fuel
                  (mkC (floc 1 [n]) [] mem1 glo1 0%nat) tra oa).
  { cbn [exec_s]. exists ta. split; [exact Ta |]. split; [exact Ra |].
    split; [intros q y _ _; apply agree_refl |].
    intros q x np nr y Hc0 Hy. exfalso. exact (Tm q x np nr y Hc0 Hy). }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1 (e :: path) al (Env (e :: path)) fuel _
              tra oa sa He' Out) as (Fu & HF).
  pose proof (ends_same uo bo wasm tbl Env Tgt al (floc 1 [n]) mem1 glo1 s' (e :: path) 0%nat _ Fu tra oa sa
                He HF (outst_end oa sa Out)) as E.
  subst sa. rewrite EgA. exact Hend.
Qed.

(* The allocator's own test of the pages it reads: the block at the frontier
   ends within them. *)
Lemma short_end : forall uo pg p sz, al_short uo pg p sz = false -> u32 (al_end uo p sz) <= u32 (shl32 pg 16).
Proof. intros uo pg p sz H. unfold al_short in H. apply Z.ltb_ge in H. exact H. Qed.

(* ══ THE THEOREM ════════════════════════════════════════════════════════ *)

Theorem own_wide_end : forall wasm al K hp Sm asks,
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
  forall E, u32 (cglo s gl) <= E ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_head uo (cmem y) (al_sz n0) = 0 -> u32 (al_end uo (cglo y gl) (al_sz n0)) <= E) ->
    u32 (cglo sf gl) <= E
    /\ forall qs ys ops ofss ws vs ads rests,
         In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws ->
         cstk ys = vs :: ads :: rests ->
         B + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= E.
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B mem glo os L F W
         d fuel path s tr o sf os1 Hc Em Hsf Hroom E HE0 Hend.
  (* where the stores go: under the frontier the execution ends with *)
  pose proof (own_wide_within wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt
                Hclz B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom) as Hwithin.
  assert (HEf : u32 (cglo sf gl) <= E).
  {
    (* the shape *)
    unfold own_wide in Hown.
    apply andb_prop in Hown. destruct Hown as [Hown Hnal].
    apply andb_prop in Hown. destruct Hown as [Hown Hta].
    apply andb_prop in Hown. destruct Hown as [Hown Hcalls].
    apply andb_prop in Hown. destruct Hown as [Hgrow Hplains].
    apply negb_true_iff in Hgrow. rewrite lone_grow_is in Hgrow.
    rewrite forallb_forall in Hplains. rewrite forallb_forall in Hcalls. rewrite forallb_forall in Hta.
    assert (Hnal' : ~ In al (reads_upto (module_trees wasm) k)).
    { intros Hi. apply negb_true_iff in Hnal. apply not_true_iff_false in Hnal. apply Hnal.
      apply existsb_exists. exists al. split; [exact Hi | apply Z.eqb_refl]. }
    (* the fifth rule's statement, of this function *)
    pose proof (proj2 (proj2 (module_prov_upto wasm al K hp Sm asks Hm))) as Hall.
    destruct (Hall f n want Hin) as [_ [tree [Ht Hw]]].
    pose proof (module_trees_sound wasm f tf (tab_in (module_trees wasm) f tf Tf)) as Ht'.
    rewrite Ht in Ht'. injection Ht' as Etree. subst tree.
    pose proof (module_trees_nodup wasm f tf Tf) as NDf.
    destruct (alloc_shape_at wasm al Hsh) as (H0al & _).
    (* every call of the tree: of the allocator, or of a function that only reads *)
    assert (Hkind : forall q x np nr, In (q, x, np, nr) (calls tf) ->
              (x = al /\ np = 1%nat /\ nr = 1%nat)
              \/ (x <> al /\ 0 <= x /\ In x (reads_upto (module_trees wasm) k)
                  /\ forall np', ~ In (q, al, np', 1%nat) (calls tf))).
    { intros q x np nr Hq. pose proof (Hcalls _ Hq) as Hk. cbn [fst snd] in Hk.
      destruct (x =? al) eqn:Ex.
      - apply Z.eqb_eq in Ex. apply andb_prop in Hk. destruct Hk as [Enp Enr].
        apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr. left. split; [exact Ex |]. split; [exact Enp | exact Enr].
      - apply Z.eqb_neq in Ex. apply andb_prop in Hk. destruct Hk as [Hk Hap].
        apply andb_prop in Hk. destruct Hk as [H0 Hro].
        apply Z.leb_le in H0. apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez).
        apply Z.eqb_eq in Ez. subst z.
        right. split; [exact Ex |]. split; [exact H0 |]. split; [exact Hz |].
        intros np' Hq'. apply negb_true_iff in Hap. apply not_true_iff_false in Hap. apply Hap.
        apply existsb_exists. exists (q, al, np', 1%nat). split; [exact Hq' |]. cbn [fst snd].
        rewrite Nat.eqb_refl, Z.eqb_refl. reflexivity. }
    (* the table of answers under which the reference run is this execution *)
    cbn [mfun] in Em. rewrite Tf in Em. injection Em as Em.
    match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
    destruct (sim uo bo (Env path) Hd fuel tf s tr o sf NDf Em Hsf (Env path)) as (Or & _ & Lr & C).
    pose proof (Lr Or (fun j _ => agree_refl Or j)) as Rr.
    (* every call of the tree is answered by the callee's own execution *)
    assert (Hcall : forall q x np nr y, In (q, x, np, nr) (calls tf) -> In (q, y) tr ->
              0 <= x /\ (np <= length (cstk y))%nat
              /\ exists tr' o' sf',
                   mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x
                        (GuardPartModExec.frame np y) = Some (tr', o')
                   /\ end_state o' = Some sf' /\ (nr <= length (cstk sf'))%nat
                   /\ omem Or (cev y) = cmem sf' /\ oglo Or (cev y) = cglo sf'
                   /\ oval Or (cev y) = (fun j => nth j (cstk sf') 0)).
    { intros q x np nr y Hq Hy.
      assert (Hx : 0 <= x /\ exists tx, tab (module_trees wasm) x = Some tx).
      { destruct (Hkind q x np nr Hq) as [(Ex & _ & _) | (_ & H0 & Hro & _)].
        - subst x. split; [exact H0al |]. exists ta. exact Ta.
        - split; [exact H0 |]. exact (reads_tree (module_trees wasm) k x Hro). }
      destruct Hx as (H0x & tx & Tx).
      destruct (C q x np nr y Hy Hq) as (Hnp & a & Ha & (B1 & B2 & B3) & _).
      split; [exact H0x |]. split; [exact Hnp |].
      unfold Hd in Ha. cbv beta iota in Ha.
      assert (E0 : (0 <=? x) = true) by (apply Z.leb_le; exact H0x).
      rewrite E0, Tx in Ha. unfold hand in Ha.
      destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x (GuardPartModExec.frame np y))
        as [[tr' o']|] eqn:Ef; [| discriminate Ha].
      destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
      destruct (nr <=? length (cstk sf'))%nat eqn:E1; [| discriminate Ha]. injection Ha as <-.
      exists tr', o', sf'. split; [reflexivity |]. split; [exact Ee |]. split; [apply Nat.leb_le; exact E1 |].
      unfold take_ans in B1, B2, B3. cbn [fst snd] in B1, B2, B3.
      split; [exact B1 |]. split; [exact B2 | exact B3]. }
    (* so the run is one the fifth rule's statement speaks of, up to each of its states *)
    assert (Hupto : forall t1 p x t2, tr = t1 ++ (p, x) :: t2 ->
              exec_r_upto uo bo (tab (module_trees wasm)) tbl d f Or fuel s t1 p x).
    { intros t1 p x t2 Etr. unfold exec_r_upto. exists tf, tr, o, t2.
      split; [exact Tf |]. split; [exact Rr |]. split; [exact Etr |].
      intros q c np nr y Hq Hy _.
      assert (Hy' : In (q, y) tr) by (rewrite Etr; apply in_or_app; left; exact Hy).
      destruct (Hcall q c np nr y Hq Hy') as (H0c & Hnp & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
      split; [exact Hnp |]. left. split; [exact H0c |].
      destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel (cev y :: path) c
                  (GuardPartModExec.frame np y) tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
      exists O', fuel, (GuardPartModExec.frame np y), tr', o', sf'.
      split; [exact He' |]. split; [| split; [exact (end_outst _ _ Ee) |]].
      - unfold entered, GuardPartModExec.frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
        intros i Hi. unfold floc.
        replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
          by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
        rewrite Nat2Z.id. reflexivity.
      - unfold handed_back. split; [exact B1 |]. split; [exact B2 |].
        intros Enr. subst nr. rewrite B3. destruct (cstk sf') as [|v0 rest0]; [cbn [length] in Hlen; lia |].
        exists rest0. reflexivity. }
    assert (Hprov : forall p j l t1 x t2 v, In (Z.of_nat p, j, l) want -> tr = t1 ++ (p, x) :: t2 ->
              nth_error (cstk x) j = Some v ->
              from (cloc s) (alloc_before uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x)
                   (alloc_before_sz uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x) l v).
    { intros p j l t1 x t2 v Hl Etr Hv. destruct (Hw p j l Hl) as (_ & Hfrom).
      exact (Hfrom uo bo tbl d Or fuel s t1 x (Hupto t1 p x t2 Etr) v Hv). }
    (* along the events: `owned`, and the frontier at or under the bound *)
    set (J := fun (pre : trace) (a : mg) =>
                owned wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 pre a /\ u32 (snd a gl) <= E).
    assert (J0 : J [] (mg_of s)).
    { split; [| unfold mg_of; cbn [snd]; exact HE0].
      exists os1. unfold mg_of. cbn [fst snd]. split; [exact Hc |]. split; [intros q np y n0 rest _ [] |].
      intros o0 Ho0 Hv0. exists o0. split; [exact Ho0 |]. split; [exact Hv0 | reflexivity]. }
    assert (Hst : steps_ok uo bo Or J [] (ncalls tf) (plains tf) (calls tf) tr).
    { split; [| split].
      - (* an instruction that is no call and writes nothing *)
        intros t1 q y t2 Et Hq [Hj HE]. cbn [app] in Hj |- *. split; [| exact HE].
        exact (owned_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 t1 q y _ Hq Hj).
      - (* a writing instruction *)
        intros t1 q i y t2 s' Et Hqi Hwq Hp [Hj HE]. cbn [app] in Hj |- *.
        pose proof (Hplains _ Hqi) as Hpi. cbn [snd] in Hpi.
        assert (Hi : (exists g, i = QGSet g) \/ own_store want (q, i) = true).
        { destruct i; try (right; exact Hpi). left. eexists. reflexivity. }
        destruct Hi as [(g & Ei) | Hos].
        + (* a `global.set` of a global other than the frontier's *)
          subst i. cbv beta iota in Hpi. apply negb_true_iff in Hpi.
          split.
          * apply Z.eqb_neq in Hpi.
            exact (owned_gset wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (t1 ++ [(q, y)]) f q g y s' Tf Hqi Hpi
                     Hp (owned_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 t1 q y _
                           (plains_ncalls tf q _ Hqi) Hj)).
          * unfold mg_of in HE |- *. cbn [snd] in HE |- *.
            rewrite (GuardCalleeExec.pstep1_glo uo bo gl (QGSet g) y s' Hp Hpi). exact HE.
        + (* a store into what the allocator answered before *)
          destruct (own_store_writes want q i Hos Hwq) as (op & ofs & w & l & Ei & Ew & H12 & Hl & Hsz).
          subst i.
          split.
          2:{ unfold mg_of in HE |- *. cbn [snd] in HE |- *.
              rewrite (GuardCalleeExec.pstep1_glo uo bo gl (QStore op ofs) y s' Hp eq_refl). exact HE. }
          assert (Ey : exists v a rest, cstk y = v :: a :: rest).
          { cbn [pstep1] in Hp. destruct (cstk y) as [|v st]; cbv beta iota in Hp; try discriminate Hp.
            destruct st as [|a rest]; cbv beta iota in Hp; try discriminate Hp. exists v, a, rest. reflexivity. }
          destruct Ey as (v & a & rest & Ey).
          assert (Hv : nth_error (cstk y) 1 = Some a) by (rewrite Ey; reflexivity).
          destruct (Hprov q 1%nat l t1 y t2 a Hl Et Hv) as (r & Hr & Hsrc).
          destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
          destruct Hsrc as [Hsrc | Hsrc].
          * destruct Hsrc as (q0 & np0 & y0 & rest0 & Hq0 & Hy0 & _ & Ea & Ey0).
            exact (owned_store wasm al gl ta tf Ta Hgl NDf uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 t1 q y s' op
                     ofs w v a rest n0 q0 np0 y0 rest0 Hj (plains_ncalls tf q _ Hqi) Hp Ew Ey H12 Hn0 Hfit Hq0 Hy0 Ey0
                     Ea).
          * (* nothing a call inside a callee's run left *)
            exfalso.
            destruct Hsrc as (q0 & c & np0 & y0 & O' & fuel' & s'' & tr' & o' & sf0 & Hq0 & _ & _ & _ & _ & _ & _ & Hai).
            destruct (Hkind q0 c np0 1%nat Hq0) as [(Ec & _ & _) | (_ & _ & Hro & _)].
            -- subst c.
               destruct d as [|d']; [exact Hai |]. cbn [alloc_in_sz] in Hai.
               destruct Hai as (tree0 & Ht0 & Hx). rewrite Ta in Ht0. injection Ht0 as Et0. subst tree0.
               destruct Hx as [Hx | Hx].
               ++ destruct Hx as (q1 & np1 & y1 & rest1 & Hq1 & _).
                  pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
               ++ destruct Hx as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
                  pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
            -- exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d c O' fuel' s'' tr' o' n0 a Hro Hai).
      - (* a call *)
        intros t1 q x np nr y t2 Et Hq Hnp [Hj HE]. cbn [app] in Hj |- *.
        assert (Hy : In (q, y) tr) by (rewrite Et; apply in_or_app; right; left; reflexivity).
        destruct (Hcall q x np nr y Hq Hy) as (_ & _ & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
        destruct (Hkind q x np nr Hq) as [(Ex & Enp & Enr) | (_ & _ & Hro & Hno)].
        + (* of the allocator: the frontier as it was, or the end of the block taken at it *)
          subst x np nr.
          destruct (cstk y) as [|n00 rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
          destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
          assert (Hends : ends uo bo wasm tbl Env Tgt al (floc 1 [n00]) (cmem y) (cglo y) sf' (cev y :: path) 0%nat).
          { exists d, fuel, tr', o'. split; [| exact Ee].
            unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef. }
          rewrite B1, B2. split.
          * apply (owned_alloc wasm al gl ta tf Ta Hgl Hsh uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 t1 q y n00
                     rest00 sf' r rest' path Hj Ey Hends Esf (Hroom q 1%nat y n00 rest00 Hq Hy Ey)).
            rewrite B3. reflexivity.
          * cbn [snd]. unfold mg_of in HE. cbn [snd] in HE.
            destruct Hj as (osj & Hcj & _).
            unfold mg_of in Hcj. cbn [fst snd] in Hcj.
            destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hcj L F W)
              as (L1 & F1 & Inv & _).
            destruct (alloc_frontier wasm al ta gl Ta Hgl Hsh uo bo tbl Env Tgt Hclz B L1 F1 (cmem y) (cglo y) path
                        (cev y) n00 sf' Inv Hends (Hroom q 1%nat y n00 rest00 Hq Hy Ey)) as [Eg | [Eh Eg]].
            -- rewrite Eg. exact HE.
            -- rewrite Eg. exact (Hend q 1%nat y n00 rest00 Hq Hy Ey Eh).
        + (* of a function that only reads: memory and the globals as they were *)
          pose proof (tro_keeps uo bo tbl Env Tgt (module_trees wasm) k x (reads_in_tro (module_trees wasm) k x Hro)
                        d fuel (cev y :: path) (GuardPartModExec.frame np y) tr' o' sf' Ef Ee) as Ek.
          unfold mg_of, GuardPartModExec.frame in Ek. cbn [cmem cglo] in Ek. injection Ek as Em' Eg'.
          rewrite B1, B2, Em', Eg'. split; [| exact HE].
          exact (owned_more wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 t1 q y _ Hno Hj). }
    destruct (walk uo bo Or J fuel tf s tr o [] Rr Hgrow J0 Hst sf Hsf) as [_ HEf].
    unfold mg_of in HEf. cbn [snd] in HEf. exact HEf. }
  split; [exact HEf |].
  intros qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys.
  destruct (Hwithin qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys) as (H1 & H2 & _).
  split; [exact H1 | lia].
Qed.

(* With the bound the bytes of `pg` pages, and the premise at each call that
   takes a block at the frontier the allocator's own test of those pages. *)
Theorem own_wide_pages : forall wasm al K hp Sm asks,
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
    u32 (cglo sf gl) <= u32 (shl32 pg 16)
    /\ forall qs ys ops ofss ws vs ads rests,
         In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws ->
         cstk ys = vs :: ads :: rests ->
         B + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= u32 (shl32 pg 16).
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B mem glo os L F W
         d fuel path s tr o sf os1 Hc Em Hsf Hroom pg HE0 Hshort.
  apply (own_wide_end wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B mem
           glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom (u32 (shl32 pg 16)) HE0).
  intros q np y n0 rest Hq Hy Ey Eh. apply short_end. exact (Hshort q np y n0 rest Hq Hy Ey Eh).
Qed.

(* ══ THE SAME OF THE SHAPE WITH A CONDITION ON THE ENTRY STATE ══════════ *)

(* The routine that takes a reference leaves the globals as they were. *)
Lemma inc_keeps_glo : forall wasm ic uo bo tbl Env Tgt loc m g sf path ev,
  inc_shape (module_trees wasm) ic = true ->
  ends uo bo wasm tbl Env Tgt ic loc m g sf path ev -> cglo sf = g.
Proof.
  intros wasm ic uo bo tbl Env Tgt loc m g sf path ev Hic He.
  destruct (module_inc_runs wasm ic Hic) as (gi & _ & Runs).
  destruct (Runs uo bo tbl Env Tgt path loc m g ev) as (d0 & tr & o & s2 & Fu & HF & Hend & Eg & _).
  pose proof (ends_same uo bo wasm tbl Env Tgt ic loc m g sf path ev d0 Fu tr o s2 He HF Hend) as E.
  subst s2. exact Eg.
Qed.

(* GuardPartTrailRef.v's `own_ref_chain`'s premises (the entry condition among
   them), a bound the frontier is at or under at entry, and the end of every
   block taken at the frontier at or under it: the frontier ends at or under
   it, and every store of the tree writes under it. *)
Theorem own_ref_end : forall wasm al K hp Sm asks,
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
  forall E, u32 (cglo s gl) <= E ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_head uo (cmem y) (al_sz n0) = 0 -> u32 (al_end uo (cglo y gl) (al_sz n0)) <= E) ->
    u32 (cglo sf gl) <= E
    /\ forall qs ys ops ofss ws vs ads rests,
         In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws ->
         cstk ys = vs :: ads :: rests ->
         B + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= E.
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo tbl Env Tgt Hclz
         B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount E HE0 Hend.
  pose proof (own_ref_within wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown
                uo bo tbl Env Tgt Hclz B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount)
    as Hwithin.
  pose proof Hics as HicsB.
  assert (HEf : u32 (cglo sf gl) <= E).
  {
    (* the shape *)
    unfold own_ref in Hown.
    apply andb_prop in Hown. destruct Hown as [Hown Hnal].
    apply andb_prop in Hown. destruct Hown as [Hown Hta].
    apply andb_prop in Hown. destruct Hown as [Hown Hcalls].
    apply andb_prop in Hown. destruct Hown as [Hgrow Hplains].
    apply negb_true_iff in Hgrow. rewrite lone_grow_is in Hgrow.
    rewrite forallb_forall in Hplains. rewrite forallb_forall in Hcalls. rewrite forallb_forall in Hta.
    rewrite forallb_forall in Hics.
    assert (Hnal' : ~ In al (reads_upto (module_trees wasm) k)).
    { intros Hi. apply negb_true_iff in Hnal. apply not_true_iff_false in Hnal. apply Hnal.
      apply existsb_exists. exists al. split; [exact Hi | apply Z.eqb_refl]. }
    (* the fifth rule's statement, of this function; and the list of the calls *)
    pose proof (proj2 (proj2 (module_prov_upto wasm al K hp Sm asks Hm))) as Hall.
    destruct (Hall f n want Hin) as [_ [tree [Ht Hw]]].
    pose proof (module_trees_sound wasm f tf (tab_in (module_trees wasm) f tf Tf)) as Ht'.
    rewrite Ht in Ht'. injection Ht' as Etree. subst tree.
    assert (Hs : tsums_ok (tab (module_trees wasm)) al K Sm = true).
    { destruct Hm as (_ & _ & Hok). unfold all_ok in Hok. cbv zeta in Hok. apply andb_prop in Hok. exact (proj1 Hok). }
    destruct (args_trees_upto uo bo (tab (module_trees wasm)) tbl al K Sm f n argw Hs Hargs) as (tree & Ht2 & Hwa).
    rewrite Tf in Ht2. injection Ht2 as Etree. subst tree.
    pose proof (module_trees_nodup wasm f tf Tf) as NDf.
    destruct (alloc_shape_at wasm al Hsh) as (H0al & _).
    (* every call of the tree: of the allocator; of a function that only reads; or of a function of `ics`, one operand
       and no result, at a byte where the list gives the operand parameters *)
    assert (Hkind : forall q x np nr, In (q, x, np, nr) (calls tf) ->
              (x = al /\ np = 1%nat /\ nr = 1%nat)
              \/ (x <> al /\ 0 <= x /\ (forall np', ~ In (q, al, np', 1%nat) (calls tf))
                  /\ (In x (reads_upto (module_trees wasm) k)
                      \/ (In x ics /\ np = 1%nat /\ nr = 0%nat /\ ref_at argw q = true)))).
    { intros q x np nr Hq. pose proof (Hcalls _ Hq) as Hk. cbn [fst snd] in Hk.
      destruct (x =? al) eqn:Ex.
      - apply Z.eqb_eq in Ex. apply andb_prop in Hk. destruct Hk as [Enp Enr].
        apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr. left. split; [exact Ex |]. split; [exact Enp | exact Enr].
      - apply Z.eqb_neq in Ex. apply andb_prop in Hk. destruct Hk as [Hk Hkk].
        apply andb_prop in Hk. destruct Hk as [H0 Hap]. apply Z.leb_le in H0.
        right. split; [exact Ex |]. split; [exact H0 |]. split.
        + intros np' Hq'. apply negb_true_iff in Hap. apply not_true_iff_false in Hap. apply Hap.
          apply existsb_exists. exists (q, al, np', 1%nat). split; [exact Hq' |]. cbn [fst snd].
          rewrite Nat.eqb_refl, Z.eqb_refl. reflexivity.
        + apply orb_prop in Hkk. destruct Hkk as [Hro | Hrf].
          * left. apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z. exact Hz.
          * right. apply andb_prop in Hrf. destruct Hrf as [Hrf Hra]. apply andb_prop in Hrf. destruct Hrf as [Hrf Enr].
            apply andb_prop in Hrf. destruct Hrf as [Hi Enp].
            apply existsb_exists in Hi. destruct Hi as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z.
            apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr.
            split; [exact Hz |]. split; [exact Enp |]. split; [exact Enr | exact Hra]. }
    (* the table of answers under which the reference run is this execution *)
    cbn [mfun] in Em. rewrite Tf in Em. injection Em as Em.
    match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
    destruct (sim uo bo (Env path) Hd fuel tf s tr o sf NDf Em Hsf (Env path)) as (Or & _ & Lr & C).
    pose proof (Lr Or (fun j _ => agree_refl Or j)) as Rr.
    (* every call of the tree is answered by the callee's own execution *)
    assert (Hcall : forall q x np nr y, In (q, x, np, nr) (calls tf) -> In (q, y) tr ->
              0 <= x /\ (np <= length (cstk y))%nat
              /\ exists tr' o' sf',
                   mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x
                        (GuardPartModExec.frame np y) = Some (tr', o')
                   /\ end_state o' = Some sf' /\ (nr <= length (cstk sf'))%nat
                   /\ omem Or (cev y) = cmem sf' /\ oglo Or (cev y) = cglo sf'
                   /\ oval Or (cev y) = (fun j => nth j (cstk sf') 0)).
    { intros q x np nr y Hq Hy.
      assert (Hx : 0 <= x /\ exists tx, tab (module_trees wasm) x = Some tx).
      { destruct (Hkind q x np nr Hq) as [(Ex & _ & _) | (_ & H0 & _ & [Hro | (Hi & _)])].
        - subst x. split; [exact H0al |]. exists ta. exact Ta.
        - split; [exact H0 |]. exact (reads_tree (module_trees wasm) k x Hro).
        - split; [exact H0 |]. pose proof (Hics x Hi) as Hsx. unfold inc_shape in Hsx.
          destruct (tab (module_trees wasm) x) as [tx|]; [| discriminate Hsx]. exists tx. reflexivity. }
      destruct Hx as (H0x & tx & Tx).
      destruct (C q x np nr y Hy Hq) as (Hnp & a & Ha & (B1 & B2 & B3) & _).
      split; [exact H0x |]. split; [exact Hnp |].
      unfold Hd in Ha. cbv beta iota in Ha.
      assert (E0 : (0 <=? x) = true) by (apply Z.leb_le; exact H0x).
      rewrite E0, Tx in Ha. unfold hand in Ha.
      destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x (GuardPartModExec.frame np y))
        as [[tr' o']|] eqn:Ef; [| discriminate Ha].
      destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
      destruct (nr <=? length (cstk sf'))%nat eqn:E1; [| discriminate Ha]. injection Ha as <-.
      exists tr', o', sf'. split; [reflexivity |]. split; [exact Ee |]. split; [apply Nat.leb_le; exact E1 |].
      unfold take_ans in B1, B2, B3. cbn [fst snd] in B1, B2, B3.
      split; [exact B1 |]. split; [exact B2 | exact B3]. }
    (* so the run is one the fifth rule's statement speaks of, up to each of its states *)
    assert (Hupto : forall t1 p x t2, tr = t1 ++ (p, x) :: t2 ->
              exec_r_upto uo bo (tab (module_trees wasm)) tbl d f Or fuel s t1 p x).
    { intros t1 p x t2 Etr. unfold exec_r_upto. exists tf, tr, o, t2.
      split; [exact Tf |]. split; [exact Rr |]. split; [exact Etr |].
      intros q c np nr y Hq Hy _.
      assert (Hy' : In (q, y) tr) by (rewrite Etr; apply in_or_app; left; exact Hy).
      destruct (Hcall q c np nr y Hq Hy') as (H0c & Hnp & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
      split; [exact Hnp |]. left. split; [exact H0c |].
      destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel (cev y :: path) c
                  (GuardPartModExec.frame np y) tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
      exists O', fuel, (GuardPartModExec.frame np y), tr', o', sf'.
      split; [exact He' |]. split; [| split; [exact (end_outst _ _ Ee) |]].
      - unfold entered, GuardPartModExec.frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
        intros i Hi. unfold floc.
        replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
          by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
        rewrite Nat2Z.id. reflexivity.
      - unfold handed_back. split; [exact B1 |]. split; [exact B2 |].
        intros Enr. subst nr. rewrite B3. destruct (cstk sf') as [|v0 rest0]; [cbn [length] in Hlen; lia |].
        exists rest0. reflexivity. }
    assert (Hprov : forall p j l t1 x t2 v, In (Z.of_nat p, j, l) want -> tr = t1 ++ (p, x) :: t2 ->
              nth_error (cstk x) j = Some v ->
              from (cloc s) (alloc_before uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x)
                   (alloc_before_sz uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x) l v).
    { intros p j l t1 x t2 v Hl Etr Hv. destruct (Hw p j l Hl) as (_ & Hfrom).
      exact (Hfrom uo bo tbl d Or fuel s t1 x (Hupto t1 p x t2 Etr) v Hv). }
    (* along the events: `ownedr`, and the frontier at or under the bound *)
    set (J := fun (pre : trace) (a : mg) =>
                ownedr wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) pre a /\ u32 (snd a gl) <= E).
    assert (J0 : J [] (mg_of s)).
    { split; [| unfold mg_of; cbn [snd]; exact HE0].
      exists os1. unfold mg_of. cbn [fst snd]. split; [exact Hc |]. split; [intros q np y n0 rest _ [] |].
      intros o0 Ho0 Hv0. exists o0. split; [exact Ho0 |]. split; [exact Hv0 |]. split; reflexivity. }
    assert (Hst : steps_ok uo bo Or J [] (ncalls tf) (plains tf) (calls tf) tr).
    { split; [| split].
      - (* an instruction that is no call and writes nothing *)
        intros t1 q y t2 Et Hq [Hj HE]. cbn [app] in Hj |- *. split; [| exact HE].
        exact (ownedr_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) t1 q y _ Hq Hj).
      - (* a writing instruction *)
        intros t1 q i y t2 s' Et Hqi Hwq Hp [Hj HE]. cbn [app] in Hj |- *.
        pose proof (Hplains _ Hqi) as Hpi. cbn [snd] in Hpi.
        assert (Hi : (exists g, i = QGSet g) \/ own_store want (q, i) = true).
        { destruct i; try (right; exact Hpi). left. eexists. reflexivity. }
        destruct Hi as [(g & Ei) | Hos].
        + subst i. cbv beta iota in Hpi. apply negb_true_iff in Hpi.
          split.
          * apply Z.eqb_neq in Hpi.
            exact (ownedr_gset wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) (t1 ++ [(q, y)]) f q g y s'
                     Tf Hqi Hpi Hp
                     (ownedr_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) t1 q y _
                        (plains_ncalls tf q _ Hqi) Hj)).
          * unfold mg_of in HE |- *. cbn [snd] in HE |- *.
            rewrite (GuardCalleeExec.pstep1_glo uo bo gl (QGSet g) y s' Hp Hpi). exact HE.
        + destruct (own_store_writes want q i Hos Hwq) as (op & ofs & w & l & Ei & Ew & H12 & Hl & Hsz).
          subst i.
          split.
          2:{ unfold mg_of in HE |- *. cbn [snd] in HE |- *.
              rewrite (GuardCalleeExec.pstep1_glo uo bo gl (QStore op ofs) y s' Hp eq_refl). exact HE. }
          assert (Ey : exists v a rest, cstk y = v :: a :: rest).
          { cbn [pstep1] in Hp. destruct (cstk y) as [|v st]; cbv beta iota in Hp; try discriminate Hp.
            destruct st as [|a rest]; cbv beta iota in Hp; try discriminate Hp. exists v, a, rest. reflexivity. }
          destruct Ey as (v & a & rest & Ey).
          assert (Hv : nth_error (cstk y) 1 = Some a) by (rewrite Ey; reflexivity).
          destruct (Hprov q 1%nat l t1 y t2 a Hl Et Hv) as (r & Hr & Hsrc).
          destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
          destruct Hsrc as [Hsrc | Hsrc].
          * destruct Hsrc as (q0 & np0 & y0 & rest0 & Hq0 & Hy0 & _ & Ea & Ey0).
            exact (ownedr_store wasm al gl ta tf Ta Hgl NDf uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) t1 q
                     y s' op ofs w v a rest n0 q0 np0 y0 rest0 Hj (plains_ncalls tf q _ Hqi) Hp Ew Ey H12 Hn0 Hfit Hq0
                     Hy0 Ey0 Ea).
          * exfalso.
            destruct Hsrc as (q0 & c & np0 & y0 & O' & fuel' & s'' & tr' & o' & sf0 & Hq0 & _ & _ & _ & _ & _ & _ & Hai).
            destruct (Hkind q0 c np0 1%nat Hq0) as [(Ec & _ & _) | (_ & _ & _ & [Hro | (_ & _ & Enr & _)])].
            -- subst c.
               destruct d as [|d']; [exact Hai |]. cbn [alloc_in_sz] in Hai.
               destruct Hai as (tree0 & Ht0 & Hx). rewrite Ta in Ht0. injection Ht0 as Et0. subst tree0.
               destruct Hx as [Hx | Hx].
               ++ destruct Hx as (q1 & np1 & y1 & rest1 & Hq1 & _).
                  pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
               ++ destruct Hx as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
                  pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
            -- exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d c O' fuel' s'' tr' o' n0 a Hro Hai).
            -- discriminate Enr.
      - (* a call *)
        intros t1 q x np nr y t2 Et Hq Hnp [Hj HE]. cbn [app] in Hj |- *.
        assert (Hy : In (q, y) tr) by (rewrite Et; apply in_or_app; right; left; reflexivity).
        destruct (Hcall q x np nr y Hq Hy) as (_ & _ & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
        destruct (Hkind q x np nr Hq) as [(Ex & Enp & Enr) | (_ & _ & Hno & [Hro | (Hi & Enp & Enr & Hra)])].
        + (* of the allocator: the frontier as it was, or the end of the block taken at it *)
          subst x np nr.
          destruct (cstk y) as [|n00 rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
          destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
          assert (Hends : ends uo bo wasm tbl Env Tgt al (floc 1 [n00]) (cmem y) (cglo y) sf' (cev y :: path) 0%nat).
          { exists d, fuel, tr', o'. split; [| exact Ee].
            unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef. }
          rewrite B1, B2. split.
          * apply (ownedr_alloc wasm al gl ta tf Ta Hgl Hsh uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) t1 q
                     y n00 rest00 sf' r rest' path Hj Ey Hends Esf (Hroom q 1%nat y n00 rest00 Hq Hy Ey)).
            rewrite B3. reflexivity.
          * cbn [snd]. unfold mg_of in HE. cbn [snd] in HE.
            destruct Hj as (osj & Hcj & _).
            unfold mg_of in Hcj. cbn [fst snd] in Hcj.
            destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hcj L F W)
              as (L1 & F1 & Inv & _).
            destruct (alloc_frontier wasm al ta gl Ta Hgl Hsh uo bo tbl Env Tgt Hclz B L1 F1 (cmem y) (cglo y) path
                        (cev y) n00 sf' Inv Hends (Hroom q 1%nat y n00 rest00 Hq Hy Ey)) as [Eg | [Eh Eg]].
            -- rewrite Eg. exact HE.
            -- rewrite Eg. exact (Hend q 1%nat y n00 rest00 Hq Hy Ey Eh).
        + (* of a function that only reads: memory and the globals as they were *)
          pose proof (tro_keeps uo bo tbl Env Tgt (module_trees wasm) k x (reads_in_tro (module_trees wasm) k x Hro)
                        d fuel (cev y :: path) (GuardPartModExec.frame np y) tr' o' sf' Ef Ee) as Ek.
          unfold mg_of, GuardPartModExec.frame in Ek. cbn [cmem cglo] in Ek. injection Ek as Em' Eg'.
          rewrite B1, B2, Em', Eg'. split; [| exact HE].
          exact (ownedr_more wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) t1 q y _ Hno Hj).
        + (* of the routine that takes a reference: the globals as they were *)
          subst np nr.
          destruct (cstk y) as [|v rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
          destruct (ref_at_in argw q Hra) as (l & Hl & Hpa).
          assert (Hv : nth_error (cstk y) 0 = Some v) by (rewrite Ey; reflexivity).
          destruct (Hwa q 0%nat l Hl d Or fuel s t1 y (Hupto t1 q y t2 Et) v Hv) as (r & Hr & Hsrc).
          destruct (par_all_in l Hpa r Hr) as (i & Er). subst r. cbn [is_src] in Hsrc.
          assert (Hends : ends uo bo wasm tbl Env Tgt x (floc 1 [v]) (cmem y) (cglo y) sf' (cev y :: path) 0%nat).
          { exists d, fuel, tr', o'. split; [| exact Ee].
            unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef. }
          destruct (Hentry (Z.of_nat q) l i Hl Hr) as (o0 & Ho0 & Hv0 & Ep).
          rewrite B1, B2. split.
          * apply (ownedr_inc wasm al gl ta tf Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) t1 q y v
                     rest00 sf' x path o0 Hj Ey Hno (Hics x Hi) Hends Ho0 Hv0).
            -- rewrite Ep. symmetry. exact Hsrc.
            -- exact (Hcount q x y v rest00 Hq Hi Hy Ey).
          * cbn [snd]. unfold mg_of in HE. cbn [snd] in HE.
            rewrite (inc_keeps_glo wasm x uo bo tbl Env Tgt (floc 1 [v]) (cmem y) (cglo y) sf' (cev y :: path) 0%nat
                       (Hics x Hi) Hends).
            exact HE. }
    destruct (walk uo bo Or J fuel tf s tr o [] Rr Hgrow J0 Hst sf Hsf) as [_ HEf].
    unfold mg_of in HEf. cbn [snd] in HEf. exact HEf. }
  split; [exact HEf |].
  intros qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys.
  destruct (Hwithin qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys) as (H1 & H2 & _).
  split; [exact H1 | lia].
Qed.

Theorem own_ref_pages : forall wasm al K hp Sm asks,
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
    u32 (cglo sf gl) <= u32 (shl32 pg 16)
    /\ forall qs ys ops ofss ws vs ads rests,
         In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws ->
         cstk ys = vs :: ads :: rests ->
         B + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= u32 (shl32 pg 16).
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo tbl Env Tgt Hclz
         B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount pg HE0 Hshort.
  apply (own_ref_end wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo tbl
           Env Tgt Hclz B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount (u32 (shl32 pg 16))
           HE0).
  intros q np y n0 rest Hq Hy Ey Eh. apply short_end. exact (Hshort q np y n0 rest Hq Hy Ey Eh).
Qed.

Print Assumptions alloc_frontier.
Print Assumptions short_end.
Print Assumptions own_wide_end.
Print Assumptions own_wide_pages.
Print Assumptions inc_keeps_glo.
Print Assumptions own_ref_end.
Print Assumptions own_ref_pages.
