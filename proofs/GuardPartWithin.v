(* THE STORES OF A FUNCTION OF THE WIDER SHAPE LIE INSIDE THE HEAP -- between
   its base and the frontier the execution ends with.

   The reference run's memory is every address: a store at any address goes
   on. GuardPartTrailWide.v's `own_wide_chain` says where an execution of a
   function of the wider shape ENDS (a state of the chain); it names no
   address the function wrote at. This file does:

     own_ref_within    the same of GuardPartTrailRef.v's shape `own_ref` (the
                       wider shape and calls of the body that takes a
                       reference, handed what a parameter held at entry),
                       under the premises of `own_ref_chain` -- its
                       condition on the state the function is entered in
                       among them. The stores of such a tree are the
                       wider shape's: into what the function allocated.
     own_wide_within   under the premises of `own_wide_chain` (the kernel
                       accepted the statement of the fifth rule; the tree is
                       of the wider shape; the module's own execution `mfun`
                       of it, entered in a state of the chain, ends in a
                       state `sf`; the allocator's premises at each of its
                       calls): AT EVERY EVENT of the execution that is a store
                       of the function's own tree -- `w` bytes at offset `ofs`
                       from the address `a` on the stack --
                           B + 12 <= u32 a + ofs
                           u32 a + ofs + w <= u32 (cglo sf gl) < 2^32
                       with `B` the heap's base and `gl` the frontier's
                       global: the bytes written are bytes of a block that is
                       live in the state the execution ends in, past its
                       head, and so below the frontier of that state.

   HOW. The fifth rule's statement says the address is what a call of the
   allocator by this tree answered, with a constant size `n0` on top, and the
   shape that the store ends within twelve and `n0` (`own_wide_chain`'s own
   first half, to that point). `own_wide_chain` says that answer is the
   pointer of a live object of the list at the end, with a capacity word of
   `n0` or more. A live object is a live block of the heap's invariant there
   (`module_calls_world`, `obj_blk`), a block lies between the base and the
   frontier, and its capacity word is its size less twelve (`heap_inv`).

   NOT SAID:
   - that the frontier is within the memory an engine gives the module. The
     model has no size of memory; `u32 (cglo sf gl)` is a number the model's
     state holds. With that number at most the bytes of the engine's memory
     -- GuardPartOwnRun.v's computed executions can be asked it, the kernel
     comparing the two numbers -- no store of the function's own tree is
     past the end of that memory. That the allocator keeps the frontier
     within the pages the environment tells it of is not this file's:
     GuardPartEnd.v's `own_wide_pages` and `own_ref_pages` say it, under the
     allocator's own premise at each call that takes a block at the frontier.
   - anything of a LOAD: the shape asks nothing of the addresses read, and a
     load past the end of an engine's memory traps there and goes on here.
   - anything of the stores INSIDE a call (the allocator's own, into the
     heads of the free lists and the head of the block it answers:
     GuardPartHeapAlloc.v's `alloc_to` says which bytes its run leaves
     changed, not where each of its stores went; the functions that only read
     hold none).
   - that the store's bytes were in a live block WHEN IT RAN (they were: the
     block is live from the allocator's answer on, nothing of this shape gives
     a block up -- but the statement is of the state at the end).
   - anything of a function outside the shape, of an execution that does not
     end in a state, or of the premises' being met. *)
From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartModBack GuardPartModMono GuardPartHeap
  GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapSeq GuardPartInc GuardPartHeapWorld GuardPartReadOnly
  GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail GuardPartTrailWide GuardPartTrailWide GuardPartTrailRef.
Import ListNotations.
Open Scope Z_scope.

Theorem own_wide_within : forall wasm al K hp Sm asks,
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
  forall qs ys ops ofss ws vs ads rests,
    In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws -> cstk ys = vs :: ads :: rests ->
    B + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= u32 (cglo sf gl) /\ u32 (cglo sf gl) < 4294967296.
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B mem glo os L F W
         d fuel path s tr o sf os1 Hc Em Hsf Hroom qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys.
  (* what `own_wide_chain` says of this execution: the state it ends in, and the allocator's answers there *)
  destruct (own_wide_chain wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz
              B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom) as (os2 & Hc2 & _ & Hfin).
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
  (* the store: its address is what a call of the allocator by this tree answered, the store within the size asked *)
  pose proof (Hplains _ Hqs) as Hpi. cbn [snd] in Hpi.
  destruct (own_store_writes want qs (QStore ops ofss) Hpi eq_refl) as (op' & ofs' & w' & l & Ei & Ew' & H12 & Hl & Hsz).
  injection Ei as <- <-. rewrite Ews in Ew'. injection Ew' as <-.
  destruct (in_split _ _ Hys) as (t1 & t2 & Et).
  assert (Hv : nth_error (cstk ys) 1 = Some ads) by (rewrite Eys; reflexivity).
  destruct (Hprov qs 1%nat l t1 ys t2 ads Hl Et Hv) as (r & Hr & Hsrc).
  destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
  destruct Hsrc as [Hsrc | Hsrc].
  - destruct Hsrc as (q0 & np0 & y0 & rest0 & Hq0 & Hy0 & _ & Ea & Ey0).
    assert (Hy0' : In (q0, y0) tr) by (rewrite Et; apply in_or_app; left; exact Hy0).
    destruct (Hkind q0 al np0 1%nat Hq0) as [(_ & Enp & _) | (Hne & _)]; [| exfalso; apply Hne; reflexivity].
    subst np0.
    destruct (Hcall q0 al 1%nat 1%nat y0 Hq0 Hy0') as (_ & _ & tr' & o' & sf' & Ef & Ee & Hlen & _ & _ & B3).
    destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
    destruct (Hfin q0 1%nat y0 n0 rest0 tr' o' sf' r rest' Hq0 Hy0' Ey0 Ef Ee Esf) as (o1 & Ho1 & Hv1 & Hp1 & Hw1).
    assert (Ear : ads = r) by (rewrite Ea, B3; reflexivity).
    (* the object is a live block of the heap's invariant at the end *)
    destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os (cmem sf) (cglo sf) os2 Hc2 L F W)
      as (L' & F' & (Inv & _ & _ & Hos)).
    destruct (obj_blk B L' (cmem sf) o1 (Hos o1 Ho1) Hv1) as (c1 & Lc).
    destruct Inv as (_ & _ & Hp2 & Hin' & _ & _ & _ & Hcap).
    destruct (Hin' (u32 (optr o1), c1) (or_introl Lc)) as (_ & HBle & Hend).
    pose proof (Hcap (u32 (optr o1), c1) Lc) as Ecap.
    unfold bend in Hend. cbn [fst snd] in HBle, Hend, Ecap.
    assert (Un : u32 n0 = n0) by (apply u32_id; unfold M32; lia).
    rewrite Ecap, Un in Hw1. rewrite Ear, <- Hp1. unfold M32 in Hp2.
    split; [lia |]. split; [lia | exact Hp2].
  - (* nothing a call inside a callee's run left *)
    exfalso.
    destruct Hsrc as (q0 & c & np0 & y0 & O' & fuel' & s'' & tr' & o' & sf0 & Hq0 & _ & _ & _ & _ & _ & _ & Hai).
    destruct (Hkind q0 c np0 1%nat Hq0) as [(Ec & _ & _) | (_ & _ & Hro & _)].
    + subst c.
      destruct d as [|d']; [exact Hai |]. cbn [alloc_in_sz] in Hai.
      destruct Hai as (tree0 & Ht0 & Hx). rewrite Ta in Ht0. injection Ht0 as Et0. subst tree0.
      destruct Hx as [Hx | Hx].
      * destruct Hx as (q1 & np1 & y1 & rest1 & Hq1 & _).
        pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
      * destruct Hx as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
        pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
    + exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d c O' fuel' s'' tr' o' n0 ads Hro Hai).
Qed.

(* The same of the shape with a condition on the entry state. *)
Theorem own_ref_within : forall wasm al K hp Sm asks,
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
  forall qs ys ops ofss ws vs ads rests,
    In (qs, ys) tr -> In (qs, QStore ops ofss) (plains tf) -> width ops = Some ws -> cstk ys = vs :: ads :: rests ->
    B + 12 <= u32 ads + ofss /\ u32 ads + ofss + ws <= u32 (cglo sf gl) /\ u32 (cglo sf gl) < 4294967296.
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo tbl Env Tgt Hclz
         B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount
         qs ys ops ofss ws vs ads rests Hys Hqs Ews Eys.
  destruct (own_ref_chain wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown
              uo bo tbl Env Tgt Hclz B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount)
    as (os2 & Hc2 & _ & Hfin).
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
  (* the store: its address is what a call of the allocator by this tree answered, the store within the size asked *)
  pose proof (Hplains _ Hqs) as Hpi. cbn [snd] in Hpi.
  destruct (own_store_writes want qs (QStore ops ofss) Hpi eq_refl) as (op' & ofs' & w' & l & Ei & Ew' & H12 & Hl & Hsz).
  injection Ei as <- <-. rewrite Ews in Ew'. injection Ew' as <-.
  destruct (in_split _ _ Hys) as (t1 & t2 & Et).
  assert (Hv : nth_error (cstk ys) 1 = Some ads) by (rewrite Eys; reflexivity).
  destruct (Hprov qs 1%nat l t1 ys t2 ads Hl Et Hv) as (r & Hr & Hsrc).
  destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
  destruct Hsrc as [Hsrc | Hsrc].
  - destruct Hsrc as (q0 & np0 & y0 & rest0 & Hq0 & Hy0 & _ & Ea & Ey0).
    assert (Hy0' : In (q0, y0) tr) by (rewrite Et; apply in_or_app; left; exact Hy0).
    destruct (Hkind q0 al np0 1%nat Hq0) as [(_ & Enp & _) | (Hne & _)]; [| exfalso; apply Hne; reflexivity].
    subst np0.
    destruct (Hcall q0 al 1%nat 1%nat y0 Hq0 Hy0') as (_ & _ & tr' & o' & sf' & Ef & Ee & Hlen & _ & _ & B3).
    destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
    destruct (Hfin q0 1%nat y0 n0 rest0 tr' o' sf' r rest' Hq0 Hy0' Ey0 Ef Ee Esf) as (o1 & Ho1 & Hv1 & Hp1 & Hw1).
    assert (Ear : ads = r) by (rewrite Ea, B3; reflexivity).
    destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os (cmem sf) (cglo sf) os2 Hc2 L F W)
      as (L' & F' & (Inv & _ & _ & Hos)).
    destruct (obj_blk B L' (cmem sf) o1 (Hos o1 Ho1) Hv1) as (c1 & Lc).
    destruct Inv as (_ & _ & Hp2 & Hin' & _ & _ & _ & Hcap).
    destruct (Hin' (u32 (optr o1), c1) (or_introl Lc)) as (_ & HBle & Hend).
    pose proof (Hcap (u32 (optr o1), c1) Lc) as Ecap.
    unfold bend in Hend. cbn [fst snd] in HBle, Hend, Ecap.
    assert (Un : u32 n0 = n0) by (apply u32_id; unfold M32; lia).
    rewrite Ecap, Un in Hw1. rewrite Ear, <- Hp1. unfold M32 in Hp2.
    split; [lia |]. split; [lia | exact Hp2].
  - exfalso.
    destruct Hsrc as (q0 & c & np0 & y0 & O' & fuel' & s'' & tr' & o' & sf0 & Hq0 & _ & _ & _ & _ & _ & _ & Hai).
    destruct (Hkind q0 c np0 1%nat Hq0) as [(Ec & _ & _) | (_ & _ & _ & [Hro | (_ & _ & Enr & _)])].
    + subst c.
      destruct d as [|d']; [exact Hai |]. cbn [alloc_in_sz] in Hai.
      destruct Hai as (tree0 & Ht0 & Hx). rewrite Ta in Ht0. injection Ht0 as Et0. subst tree0.
      destruct Hx as [Hx | Hx].
      * destruct Hx as (q1 & np1 & y1 & rest1 & Hq1 & _).
        pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
      * destruct Hx as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
        pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
    + exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d c O' fuel' s'' tr' o' n0 ads Hro Hai).
    + discriminate Enr.
Qed.

Print Assumptions own_wide_within.
Print Assumptions own_ref_within.
