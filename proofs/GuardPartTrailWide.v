(* GuardPartTrailWide.v -- THE WIDER SHAPE: a function that stores only into
   what it allocated, and may besides set globals other than the frontier's
   and call functions that only read. The module's own execution of it,
   entered at a state of the chain, ends at a state of the chain.

   GuardPartTrail.v's `own_fun_chain` is of a tree whose calls are all of the
   allocator and whose writing instructions are all stores into what those
   calls answered. Here the shape is GuardPartOwnShape.v's `own_wide`:

     - a `global.set` of a global other than the frontier's is a step of the
       chain that keeps the list of objects (`CFOff`: `owned_gset`);
     - a call, by index, of a function that only reads, to a depth of calls
       (`reads_upto`), leaves memory and the globals as they were
       (GuardPartLeaves.v's `tro_keeps`, through `reads_in_tro`), and no
       call of the allocator runs inside it (`reads_no_alloc`): what the
       fifth rule's statement calls "what a call of the allocator left" is
       still what a call BY THIS TREE left.

     reads_in_tro      a function of `reads_upto` is one of GuardPartLeaves.v's
                       `tro` (the two readings of "only reads" agree that
                       way).
     reads_no_alloc    in an execution of such a function nothing is "what a
                       call of the allocator left", when the allocator is
                       not such a function itself.
     owned_gset        what GuardPartTrail.v carries along the events, across
                       a `global.set` of a global other than the frontier's.
     own_wide_chain    THE THEOREM.

   NOT SAID. Anything of a function that calls a function that writes (but
   the allocator), calls through the table or an import, copies, fills, sets
   the frontier's global, or stores into what it was handed or into a
   block's header. The allocator's premises are taken at each of its calls,
   as in `own_fun_chain`; the execution is one that ends. That a function
   "only reads" is read of its tree and of the trees it calls, to the depth
   `k` given: a function whose calls go deeper is not of the list. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartModBack GuardPartModMono GuardPartHeap
  GuardPartHeapAlloc GuardPartHeapSeq GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps
  GuardPartOwnShape GuardPartTrail.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE FUNCTIONS THAT ONLY READ ═══════════════════════════════════════ *)

(* The rounds only add. *)
Lemma reads_mono : forall MT k x, In x (reads_upto MT k) -> In x (reads_upto MT (S k)).
Proof.
  intros MT. induction k as [|k IH]; intros x Hx; [destruct Hx |].
  cbn [reads_upto] in Hx. apply filter_In in Hx. destruct Hx as [Hin Hok].
  change (In x (filter (reads_ok MT (reads_upto MT (S k))) (map fst MT))).
  apply filter_In. split; [exact Hin |].
  unfold reads_ok in *. destruct (tab MT x) as [t|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [Hq Hci]. rewrite Hq. cbn [andb].
  rewrite forallb_forall in Hci. apply forallb_forall. intros c Hc. specialize (Hci c Hc).
  cbv beta in Hci |- *.
  apply andb_prop in Hci. destruct Hci as [H0 Hro]. rewrite H0. cbn [andb].
  apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply existsb_exists. exists z.
  split; [exact (IH z Hz) | exact Ez].
Qed.

Lemma reads_tree : forall MT k x, In x (reads_upto MT k) -> exists t, tab MT x = Some t.
Proof.
  intros MT k x Hx. destruct k as [|k]; [destruct Hx |].
  cbn [reads_upto] in Hx. apply filter_In in Hx. destruct Hx as [_ Hok].
  unfold reads_ok in Hok. destruct (tab MT x) as [t|]; [exists t; reflexivity | discriminate Hok].
Qed.

(* A function called by one of the list is by index, and of the list. *)
Lemma reads_calls : forall MT k c tree q x np nr,
  In c (reads_upto MT k) -> tab MT c = Some tree -> In (q, x, np, nr) (calls tree) ->
  0 <= x /\ In x (reads_upto MT k).
Proof.
  intros MT k c tree q x np nr Hc Ht Hq. destruct k as [|k]; [destruct Hc |].
  pose proof Hc as Hc'. cbn [reads_upto] in Hc'. apply filter_In in Hc'. destruct Hc' as [_ Hok].
  unfold reads_ok in Hok. rewrite Ht in Hok. apply andb_prop in Hok. destruct Hok as [_ Hci].
  rewrite forallb_forall in Hci. specialize (Hci _ Hq). cbn [fst snd] in Hci.
  apply andb_prop in Hci. destruct Hci as [H0 Hro]. apply Z.leb_le in H0.
  apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z.
  split; [exact H0 | exact (reads_mono MT k x Hz)].
Qed.

(* A writing instruction of a tree is one that writes. *)
Lemma writes_wr_all : forall b,
  Forall (fun n => forall i, In i (writes1 n) -> qplain i = false) b ->
  forall i, In i (flat_map writes1 b) -> qplain i = false.
Proof.
  intros b Hb. induction Hb as [|n r Hn _ IH]; intros i Hin; cbn [flat_map] in Hin; [contradiction |].
  apply in_app_or in Hin. destruct Hin as [Hin | Hin]; [exact (Hn i Hin) | exact (IH i Hin)].
Qed.

Lemma writes1_wr : forall n i, In i (writes1 n) -> qplain i = false.
Proof.
  apply (each_node (fun n => forall i, In i (writes1 n) -> qplain i = false)).
  - intros p res body Hb i Hin. cbn [writes1] in Hin. exact (writes_wr_all body Hb i Hin).
  - intros p res body Hb i Hin. cbn [writes1] in Hin. exact (writes_wr_all body Hb i Hin).
  - intros p res he thn els Ht He i Hin. cbn [writes1] in Hin.
    apply in_app_or in Hin.
    destruct Hin as [Hin | Hin]; [exact (writes_wr_all thn Ht i Hin) | exact (writes_wr_all els He i Hin)].
  - intros n. destruct n as [pos i0 | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                            | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; try exact I;
      try (intros i Hin; cbn [writes1] in Hin; contradiction).
    intros i Hin. cbn [writes1] in Hin. destruct (qplain i0) eqn:Eq; [contradiction |].
    destruct Hin as [<- | []]. exact Eq.
Qed.

(* GuardPartOwnShape.v's reading of "writes nothing of its own" is
   GuardPartLeaves.v's. *)
Lemma lone_writes_none : forall t,
  forallb (fun qi => lone_plain (snd qi)) (plains t) = true -> lone_grow t = false -> writes_none t = true.
Proof.
  intros t Hp Hg. unfold writes_none. destruct (writes t) as [|w ws] eqn:Ew.
  - rewrite <- lone_grow_is, Hg. reflexivity.
  - exfalso.
    assert (Hin : In w (writes t)) by (rewrite Ew; left; reflexivity).
    destruct (writes_plains t w Hin) as (q & Hq).
    rewrite forallb_forall in Hp. specialize (Hp _ Hq). cbn [snd] in Hp. rewrite lone_plain_is in Hp.
    assert (Hw : qplain w = false).
    { unfold writes in Hin. apply (writes_wr_all t); [| exact Hin].
      apply Forall_forall. intros n _. exact (writes1_wr n). }
    rewrite Hw in Hp. discriminate Hp.
Qed.

Lemma reads_in_tro : forall MT k x, In x (reads_upto MT k) -> In x (tro MT k).
Proof.
  intros MT. induction k as [|k IH]; intros x Hx; [destruct Hx |].
  cbn [reads_upto] in Hx. apply filter_In in Hx. destruct Hx as [Hin Hok].
  cbn [tro]. unfold tro_step. apply filter_In. split; [exact Hin |].
  unfold reads_ok in Hok. unfold tro_ok. destruct (tab MT x) as [t|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [Hok Hci]. apply andb_prop in Hok. destruct Hok as [Hp Hg].
  apply negb_true_iff in Hg.
  rewrite (lone_writes_none t Hp Hg). cbn [andb].
  unfold calls_among. rewrite forallb_forall in Hci. apply forallb_forall. intros c Hc. specialize (Hci c Hc).
  cbv beta in Hci |- *.
  apply andb_prop in Hci. destruct Hci as [H0 Hro]. rewrite H0. cbn [andb].
  apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply existsb_exists. exists z.
  split; [exact (IH z Hz) | exact Ez].
Qed.

(* In an execution of a function that only reads, nothing is "what a call of
   the allocator left" (the fifth rule's `alloc_in_sz`): no call in it, as
   deep as it goes, is of the allocator, when the allocator is no such
   function. *)
Lemma reads_no_alloc : forall uo bo MT tbl al k,
  ~ In al (reads_upto MT k) ->
  forall d c O' fuel' s' tr' o' n v,
    In c (reads_upto MT k) -> ~ alloc_in_sz uo bo (tab MT) tbl al d c O' fuel' s' tr' o' n v.
Proof.
  intros uo bo MT tbl al k Hal. induction d as [|d IH]; intros c O' fuel' s' tr' o' n v Hc Hai; [exact Hai |].
  cbn [alloc_in_sz] in Hai. destruct Hai as (tree & Ht & [H | H]).
  - destruct H as (q & np & y & rest & Hq & _).
    exact (Hal (proj2 (reads_calls MT k c tree q al np 1%nat Hc Ht Hq))).
  - destruct H as (q & x & np & y & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq & _ & _ & _ & _ & _ & Hx).
    exact (IH x O1 fuel1 s1 tr1 o1 n v (proj2 (reads_calls MT k c tree q x np 1%nat Hc Ht Hq)) Hx).
Qed.

(* ══ WHAT IS CARRIED ALONG THE EVENTS, ACROSS THE TWO NEW STEPS ══════════ *)

(* One event more, at a position where no call of the allocator stands. *)
Lemma owned_more : forall wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA pre q y a,
  (forall np, ~ In (q, al, np, 1%nat) (calls tf)) ->
  owned wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA pre a ->
  owned wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA (pre ++ [(q, y)]) a.
Proof.
  intros wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA pre q y a Hno (os1 & Hc & Hall & Hkeep).
  exists os1. split; [exact Hc |]. split; [| exact Hkeep].
  intros q' np y' n0 rest Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  - exact (Hall q' np y' n0 rest Hcl Hin Est).
  - injection E as <- <-. exfalso. exact (Hno np Hcl).
Qed.

(* A `global.set` of a global other than the frontier's, by a tree of the
   module: a step of the chain that keeps the list of objects (`CFOff`: a
   global a tree sets is none that no body sets), and memory as it was. *)
Lemma owned_gset : forall wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA pre f q g y s',
  tab (module_trees wasm) f = Some tf -> In (q, QGSet g) (plains tf) -> g <> gl ->
  pstep1 uo bo (QGSet g) y = Some s' ->
  owned wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA pre (mg_of y) ->
  owned wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA pre (mg_of s').
Proof.
  intros wasm al gl tf uo bo tbl Env Tgt B mem glo os Or osA pre f q g y s' Tf Hq Hg Hp (os1 & Hc & Hall & Hkeep).
  unfold mg_of in Hc, Hall. cbn [fst snd] in Hc, Hall.
  cbn [pstep1] in Hp. destruct (cstk y) as [|a r]; [discriminate Hp |]. injection Hp as <-.
  exists os1. unfold mg_of. cbn [fst snd cmem cglo].
  split; [| split; [exact Hall | exact Hkeep]].
  apply (CFOff uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 (cmem y) (upd_loc (cglo y) g a) Hc).
  - unfold upd_loc. destruct (g =? gl) eqn:Eg; [apply Z.eqb_eq in Eg; contradiction | reflexivity].
  - intros g' Hn. unfold upd_loc. destruct (g =? g') eqn:Eg; [| reflexivity].
    apply Z.eqb_eq in Eg. subst g'. exfalso.
    unfold never_sets in Hn. rewrite forallb_forall in Hn.
    specialize (Hn (f, tf) (tab_in (module_trees wasm) f tf Tf)). cbn [snd] in Hn.
    unfold no_gset in Hn. rewrite forallb_forall in Hn. specialize (Hn (q, QGSet g) Hq).
    cbn [snd gsets] in Hn. rewrite Z.eqb_refl in Hn. discriminate Hn.
  - intros x _. reflexivity.
  - intros l bs x _ _. reflexivity.
Qed.

(* ══ THE THEOREM ════════════════════════════════════════════════════════ *)

(* A function `f` of a module the kernel accepted the fifth rule's statement
   for (`module_prov`, `(f, n, want)` one of its entries), whose tree is
   `own_wide`, with `gl` the frontier's global and the functions that only
   read to a depth of `k` calls: it asks no `memory.grow`; every call in it
   is of the allocator or, by index, of a function that only reads; every
   writing instruction in it is a `global.set` of a global other than the
   frontier's, or a store, twelve bytes or more past an address the
   statement lists with sources that are all calls of the allocator with a
   constant size, and ending within that size.

   THE MODULE'S OWN EXECUTION OF `f`, entered at a state of the chain and
   ended in a state, under the allocator's premises at each of its calls,
   ENDS AT A STATE OF THE CHAIN; every live object of the list it was
   entered with is, at its pointer, a live object of the list it ends with;
   and what the allocator's own execution answered at each call of it by
   this tree is the pointer of a live object of the list at the end, whose
   capacity word is the size asked or more.

   NOT SAID: see the head of this file, and `own_fun_chain`'s. *)
Theorem own_wide_chain : forall wasm al K hp Sm asks,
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
    exists os2, calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem sf) (cglo sf) os2
      /\ (forall o0, In o0 os1 -> olive o0 = true ->
            exists o', In o' os2 /\ olive o' = true /\ u32 (optr o') = u32 (optr o0))
      /\ forall q np y n0 rest tr' o' sf' r rest',
           In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
           mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) al (GuardPartModExec.frame 1 y)
             = Some (tr', o') ->
           end_state o' = Some sf' -> cstk sf' = r :: rest' ->
           exists o1, In o1 os2 /\ olive o1 = true /\ u32 (optr o1) = u32 r
                      /\ u32 n0 <= word (cmem sf) (u32 (optr o1) + 8).
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B mem glo os L F W
         d fuel path s tr o sf os1 Hc Em Hsf Hroom.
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
  (* along the events *)
  set (J := owned wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1).
  assert (J0 : J [] (mg_of s)).
  { exists os1. unfold mg_of. cbn [fst snd]. split; [exact Hc |]. split; [intros q np y n0 rest _ [] |].
    intros o0 Ho0 Hv0. exists o0. split; [exact Ho0 |]. split; [exact Hv0 | reflexivity]. }
  assert (Hst : steps_ok uo bo Or J [] (ncalls tf) (plains tf) (calls tf) tr).
  { split; [| split].
    - (* an instruction that is no call and writes nothing *)
      intros t1 q y t2 Et Hq Hj. cbn [app] in Hj |- *.
      exact (owned_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 t1 q y _ Hq Hj).
    - (* a writing instruction *)
      intros t1 q i y t2 s' Et Hqi Hwq Hp Hj. cbn [app] in Hj |- *.
      pose proof (Hplains _ Hqi) as Hpi. cbn [snd] in Hpi.
      assert (Hi : (exists g, i = QGSet g) \/ own_store want (q, i) = true).
      { destruct i; try (right; exact Hpi). left. eexists. reflexivity. }
      destruct Hi as [(g & Ei) | Hos].
      + (* a `global.set` of a global other than the frontier's *)
        subst i. cbv beta iota in Hpi. apply negb_true_iff in Hpi. apply Z.eqb_neq in Hpi.
        exact (owned_gset wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (t1 ++ [(q, y)]) f q g y s' Tf Hqi Hpi Hp
                 (owned_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 t1 q y _
                    (plains_ncalls tf q _ Hqi) Hj)).
      + (* a store into what the allocator answered before *)
        destruct (own_store_writes want q i Hos Hwq) as (op & ofs & w & l & Ei & Ew & H12 & Hl & Hsz).
        subst i.
        assert (Ey : exists v a rest, cstk y = v :: a :: rest).
        { cbn [pstep1] in Hp. destruct (cstk y) as [|v st]; cbv beta iota in Hp; try discriminate Hp.
          destruct st as [|a rest]; cbv beta iota in Hp; try discriminate Hp. exists v, a, rest. reflexivity. }
        destruct Ey as (v & a & rest & Ey).
        assert (Hv : nth_error (cstk y) 1 = Some a) by (rewrite Ey; reflexivity).
        destruct (Hprov q 1%nat l t1 y t2 a Hl Et Hv) as (r & Hr & Hsrc).
        destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
        destruct Hsrc as [Hsrc | Hsrc].
        * destruct Hsrc as (q0 & np0 & y0 & rest0 & Hq0 & Hy0 & _ & Ea & Ey0).
          exact (owned_store wasm al gl ta tf Ta Hgl NDf uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 t1 q y s' op ofs w
                   v a rest n0 q0 np0 y0 rest0 Hj (plains_ncalls tf q _ Hqi) Hp Ew Ey H12 Hn0 Hfit Hq0 Hy0 Ey0 Ea).
        * (* nothing a call inside a callee's run left *)
          exfalso.
          destruct Hsrc as (q0 & c & np0 & y0 & O' & fuel' & s'' & tr' & o' & sf0 & Hq0 & _ & _ & _ & _ & _ & _ & Hai).
          destruct (Hkind q0 c np0 1%nat Hq0) as [(Ec & _ & _) | (_ & _ & Hro & _)].
          -- (* the allocator: its tree holds no call that leaves one result *)
             subst c.
             destruct d as [|d']; [exact Hai |]. cbn [alloc_in_sz] in Hai.
             destruct Hai as (tree0 & Ht0 & Hx). rewrite Ta in Ht0. injection Ht0 as Et0. subst tree0.
             destruct Hx as [Hx | Hx].
             ++ destruct Hx as (q1 & np1 & y1 & rest1 & Hq1 & _).
                pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
             ++ destruct Hx as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
                pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
          -- (* a function that only reads: no call of the allocator runs inside it *)
             exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d c O' fuel' s'' tr' o' n0 a Hro Hai).
    - (* a call *)
      intros t1 q x np nr y t2 Et Hq Hnp Hj. cbn [app] in Hj |- *.
      assert (Hy : In (q, y) tr) by (rewrite Et; apply in_or_app; right; left; reflexivity).
      destruct (Hcall q x np nr y Hq Hy) as (_ & _ & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
      destruct (Hkind q x np nr Hq) as [(Ex & Enp & Enr) | (_ & _ & Hro & Hno)].
      + (* of the allocator *)
        subst x np nr.
        destruct (cstk y) as [|n00 rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
        destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
        rewrite B1, B2.
        apply (owned_alloc wasm al gl ta tf Ta Hgl Hsh uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 t1 q y n00 rest00
                 sf' r rest' path Hj Ey).
        * exists d, fuel, tr', o'. split; [| exact Ee].
          unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef.
        * exact Esf.
        * exact (Hroom q 1%nat y n00 rest00 Hq Hy Ey).
        * rewrite B3. reflexivity.
      + (* of a function that only reads: memory and the globals as they were *)
        pose proof (tro_keeps uo bo tbl Env Tgt (module_trees wasm) k x (reads_in_tro (module_trees wasm) k x Hro)
                      d fuel (cev y :: path) (GuardPartModExec.frame np y) tr' o' sf' Ef Ee) as Ek.
        unfold mg_of, GuardPartModExec.frame in Ek. cbn [cmem cglo] in Ek. injection Ek as Em' Eg'.
        rewrite B1, B2, Em', Eg'.
        exact (owned_more wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 t1 q y _ Hno Hj). }
  destruct (walk uo bo Or J fuel tf s tr o [] Rr Hgrow J0 Hst sf Hsf) as (os2 & Hc2 & Hall2 & Hkeep).
  exists os2. split; [exact Hc2 |]. split; [exact Hkeep |].
  (* what the allocator answered at a call of this tree: a live object of the list at the end *)
  intros q np y n0 rest tr' o' sf' r rest' Hq Hy Ey Ef Ee Esf.
  destruct (Hall2 q np y n0 rest Hq Hy Ey) as (o1 & Ho1 & Hv1 & Hp1 & Hw1).
  exists o1. split; [exact Ho1 |]. split; [exact Hv1 |]. split; [| exact Hw1].
  rewrite Hp1.
  destruct (Hkind q al np 1%nat Hq) as [(_ & Enp & _) | (Hne & _)]; [| exfalso; apply Hne; reflexivity].
  subst np.
  destruct (Hcall q al 1%nat 1%nat y Hq Hy) as (_ & _ & tr'' & o'' & sf'' & Ef' & Ee' & _ & _ & _ & B3).
  rewrite Ef in Ef'. injection Ef' as <- <-. rewrite Ee in Ee'. injection Ee' as <-.
  rewrite B3, Esf. reflexivity.
Qed.

Print Assumptions reads_in_tro.
Print Assumptions reads_no_alloc.
Print Assumptions owned_gset.
Print Assumptions own_wide_chain.
