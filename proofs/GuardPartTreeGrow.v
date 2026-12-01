(* Almide trust spine — the keyed table's tree, when the put grows the table.

   GuardPartTreeTab.v says a put on a table with room keeps `tree_tab`. Here
   the put on a FULL table: it asks the allocator for a block of twice the
   room, copies the table there, gives the old one up, and inserts into the
   copy (GuardPartPutHeap.v).

     holds_moved    a tree read at one table is the same tree read at
                    another whose slots' words are the same.
     tree_moved     so `tree_tab c` of a table is `tree_tab c` of a block
                    whose words -- root, count, the slots' -- are the
                    table's.
     mset_grow_words
                    the block the insert routine is called on has the old
                    table's words (the conclusion GuardPartPutHeap.v's
                    `mset_grow_heap` reaches and does not state).
     mset_grow_tree so EVERY execution of the put that follows its calls,
                    from a full `tree_tab c`, the allocator's answer the end
                    of a quiet run of its own tree and its block apart from
                    the table: ends in `tree_tab (c + 1)` at the new block,
                    room `2 * c`.
     msets_heap_grow_tree, msets_heap_full_tree
                    that, of a put the kernel's list `msets_heap` answers
                    `true` for (comparison: the strings' order) -- and THERE
                    IS such an execution, with no premise on the child
                    words.

   NOT SAID: that the allocator's block is apart from the table (a premise
   here; a theorem on a heap in the invariant: GuardPartHeapPut.v); blocks
   over 65,536 bytes. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardPartFreeTop GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartPutFullRuns GuardPartTree GuardPartTreeBal
  GuardPartTreeIns GuardPartTreeTab.
Import ListNotations.
Open Scope Z_scope.

Lemma holds_moved : forall t r m M T x,
  (forall i, In i (nodes T) ->
     fld M r i 40 = fld m t i 40 /\ fld M r i 44 = fld m t i 44 /\ fld M r i 48 = fld m t i 48) ->
  holds t m T x -> holds r M T x.
Proof.
  intros t r m M T. induction T as [|a l IHl r0 IHr]; intros x H Hh; [exact Hh |].
  cbn [holds] in Hh |- *. destruct Hh as (-> & Hl & Hr & Hg).
  destruct (H a ltac:(cbn [nodes]; left; reflexivity)) as (E1 & E2 & E3).
  rewrite E1, E2, E3. split; [reflexivity |]. split; [| split; [| exact Hg]].
  - apply IHl; [| exact Hl]. intros i Hi. apply H. cbn [nodes]. right. apply in_or_app. left. exact Hi.
  - apply IHr; [| exact Hr]. intros i Hi. apply H. cbn [nodes]. right. apply in_or_app. right. exact Hi.
Qed.

Lemma tree_moved : forall c t r mem M,
  0 <= c -> arr_fits c t -> arr_fits c r -> tree_tab c t mem ->
  (forall off, 12 <= off -> off + 4 <= 36 + 16 * (c + 1) -> off + 4 <= 32 \/ 36 <= off ->
     word M (u32 r + off) = word mem (u32 t + off)) ->
  tree_tab c r M.
Proof.
  intros c t r mem M Hc Ft Fr (T & HT & PT & Z0 & K1 & K2 & Cn) W.
  assert (FW : forall i off, 0 <= i <= c -> off = 40 \/ off = 44 \/ off = 48 -> fld M r i off = fld mem t i off).
  { intros i off Hi Ho. unfold fld. rewrite (slot_lin c r i Fr Hi), (slot_lin c t i Ft Hi).
    replace (u32 r + 16 * i + off) with (u32 r + (16 * i + off)) by lia.
    replace (u32 t + 16 * i + off) with (u32 t + (16 * i + off)) by lia.
    apply W; destruct Ho as [-> | [-> | ->]]; lia. }
  assert (IT : ids_in c T) by (intros i Hi; apply ones_in; exact (Permutation_in _ PT Hi)).
  exists T. split; [| split; [exact PT | split; [| split; [| split]]]].
  - rewrite (W 24) by lia. apply (holds_moved t r mem M T _); [| exact HT].
    intros i Hi. specialize (IT i Hi). repeat split; apply FW; lia.
  - unfold zero0. rewrite FW by lia. exact Z0.
  - rewrite FW by lia. exact K1.
  - rewrite FW by lia. exact K2.
  - rewrite (W 28) by lia. exact Cn.
Qed.

Print Assumptions holds_moved.
Print Assumptions tree_moved.

Section Grow.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

Variable f cmp bal ra rb : Z.
Variable rhof rhob : nat -> nat.
Hypothesis Hf : trees f = Some (repos rhof (ins_tree cmp f bal)).
Hypothesis Hb : trees bal = Some (repos rhob (bal_tree ra rb)).
Hypothesis Hra : trees ra = Some (rot_tree 44 40).
Hypothesis Hrb : trees rb = Some (rot_tree 40 44).
Hypothesis Hc : trees cmp = Some cmp_tree.
Hypothesis Hq : quiet cmp_tree = true.
Hypothesis Hf0 : 0 <= f.
Hypothesis Hb0 : 0 <= bal.
Hypothesis Hra0 : 0 <= ra.
Hypothesis Hrb0 : 0 <= rb.
Hypothesis Hc0 : 0 <= cmp.

Variable al dc : Z.
Variable ta : list node.
Hypothesis Haw : alloc_writes ta.
Hypothesis Hdc : trees dc = Some free_tree.
Hypothesis Hdc0 : 0 <= dc.
Hypothesis Hclz : clz_means uo.

Theorem mset_grow_words : forall rhom fm d Or fuel s tr o,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  forall c, tab_room c (cloc s 0) (cmem s) -> arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0) ->
  ms_room (cmem s) (cloc s 0) = false ->
  let t := cloc s 0 in
  let r := oval Or (cev s) 0%nat in
  alloc_answer uo bo ta Or (cev s) (cmem s) (cglo s) (ms_size (cmem s) t) ->
  arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
  (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
  word (cmem s) (u32 t + 8) <= 65524 ->
  forall off, 12 <= off -> off + 4 <= 36 + 16 * (c + 1) -> off + 4 <= 32 \/ 36 <= off ->
    word (omem Or (S (cev s))) (u32 r + off) = word (cmem s) (u32 t + off).
Proof using Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0 Haw Hdc Hdc0 Hclz.
  intros rhom fm d Or fuel s tr1 o Hm He Hs s' Hs' c TR HB Hroom t r Hans HBr Hr100 Ht100 Hdis Hcap.
  pose proof (mset_room uo bo trees tbl f cmp bal ra rb cmp_tree rhof rhob Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0
                rhom fm al dc d Or fuel s tr1 o Hm He Hs s' Hs' c TR HB) as R.
  rewrite Hroom in R. destruct R as (Ecap & R). fold t r in Ecap, R.
  pose proof TR as TR0. destruct TR0 as ((Ec & _ & _) & _ & _). fold t in Ec.
  pose proof (word_range (cmem s) (u32 t + 28)) as Rc. rewrite Ec in Rc.
  pose proof (u32_range t) as Bt. pose proof (u32_range r) as Br.
  pose proof HB as HB'. unfold arr_fits in HB'. fold t in HB'. rewrite Ecap in HB'.
  pose proof HBr as HBr'. unfold arr_fits in HBr'.
  destruct (exec_r_repos uo bo trees tbl rhom (mset_tree al dc f) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & Hcalls).
  assert (Ho : o <> OFuel) by (intros ->; exact Hs').
  pose proof (mset_ends uo bo Or al dc f fuel s tr o Hrun Hs s' Hs') as P.
  unfold mset_post in P. cbv zeta in P. rewrite Hroom in P. fold t r in P.
  destruct P as (_ & _ & _ & S2 & M2 & E2 & _).
  assert (HA : forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> omem Or (cev s) z = cmem s z)
    by exact (answer_frame uo bo ta Or (cev s) (cmem s) (cglo s) _ Haw Hans).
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
    { apply (free_small_block_top uo bo O' fuel' s0 tr0 o0 Hclz); [| exact Hrun0].
      change (word (cmem s0) (u32 (cloc s0 0) + 8) <= 65524). rewrite L0, Em'.
      rewrite (word_ext G (cmem s) (u32 t + 8)); [exact Hcap |].
      intros x Hx. apply HG; lia. }
    intros z Hz1 Hz2.
    destruct (free_writes uo bo O' fuel' s0 tr0 o0 Hrun0 Hsm z ltac:(rewrite L0; exact Hz1) Hz2) as [_ Fz].
    rewrite <- Y2e, Bm. rewrite (Fz sf Hsf). rewrite Em'. reflexivity. }
  destruct (R HBr ltac:(intros x Hx; unfold inblock in Hx; apply HA; lia)
              ltac:(intros x Hx; unfold inblock in Hx; apply HM; lia)) as (_ & _ & _ & _ & W).
  exact W.
Qed.

Theorem mset_grow_tree : forall rhom fm d Or fuel s tr o,
  trees fm = Some (repos rhom (mset_tree al dc f)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  forall c, tree_tab c (cloc s 0) (cmem s) -> ms_cap (cmem s) (cloc s 0) = c -> 1 <= c ->
  arr_fits c (cloc s 0) -> ms_room (cmem s) (cloc s 0) = false ->
  let t := cloc s 0 in
  let r := oval Or (cev s) 0%nat in
  alloc_answer uo bo ta Or (cev s) (cmem s) (cglo s) (ms_size (cmem s) t) ->
  arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
  (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
  word (cmem s) (u32 t + 8) <= 65524 ->
  tree_tab (c + 1) r (cmem s') /\ ms_cap (cmem s') r = 2 * c /\ cstk s' = [r]
  /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
        ~ (48 <= a < 100) -> cmem s' a = cmem s a).
Proof using Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0 Haw Hdc Hdc0 Hclz.
  intros rhom fm d Or fuel s tr o Hm He Hs s' Hs' c HT Ecap C1 Ft Hroom t r Hans HBr Hr100 Ht100 Hdis Hcap.
  destruct (tree_tab_ok c t Ft c (cmem s) ltac:(lia) HT) as [Tok _].
  assert (TR : tab_room c (cloc s 0) (cmem s)).
  { split; [exact Tok |]. rewrite Ecap. lia. }
  assert (HB : arr_fits (ms_cap (cmem s) (cloc s 0)) (cloc s 0)) by (rewrite Ecap; exact Ft).
  destruct (mset_grow_heap uo bo trees tbl f cmp bal ra rb cmp_tree rhof rhob Hf Hb Hra Hrb Hc Hq Hf0 Hb0 Hra0 Hrb0 Hc0
              al dc ta Haw Hdc Hdc0 Hclz rhom fm d Or fuel s tr o Hm He Hs s' Hs' c TR HB Hroom Hans HBr Hr100 Ht100
              Hdis Hcap) as (_ & Sst & Ecap' & Fr).
  pose proof (mset_grow_words rhom fm d Or fuel s tr o Hm He Hs s' Hs' c TR HB Hroom Hans HBr Hr100 Ht100
                Hdis Hcap) as W.
  fold t r in Sst, Ecap', Fr, W.
  assert (Frr : arr_fits c r) by (unfold arr_fits in *; lia).
  pose proof (tree_moved c t r (cmem s) (omem Or (S (cev s))) ltac:(lia) Ft Frr HT W) as TM.
  destruct (mset_state uo bo trees tbl f cmp bal ra rb rhof rhob Hf Hb Hra Hrb Hc Hf0 Hb0 Hra0 Hrb0 Hc0
              rhom fm al dc d Or fuel s tr o Hm He Hs s' Hs') as (m2 & r2 & E & Em & _).
  rewrite Hroom in E, Em. fold r in E, Em.
  destruct (tree_put (2 * c) r HBr c (omem Or (S (cev s))) d _ _ _ _ _ m2 r2 ltac:(lia) ltac:(lia) TM E) as [T1 _].
  split; [rewrite Em; exact T1 |]. split; [exact Ecap' |]. split; [exact Sst | exact Fr].
Qed.

End Grow.

Print Assumptions mset_grow_words.
Print Assumptions mset_grow_tree.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Lemma cmp_quiet : quiet cmp_tree = true.
Proof. reflexivity. Qed.

(* Of a put `msets_heap` answers `true` for whose comparison `cmps_all`
   answers `true` for: every execution from a full table. *)
Theorem msets_heap_grow_tree : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta, tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall d Or fuel s tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel s tr o -> cstk s = [] ->
    forall s', outst o s' ->
    forall c, tree_tab c (cloc s 0) (cmem s) -> ms_cap (cmem s) (cloc s 0) = c -> 1 <= c ->
    arr_fits c (cloc s 0) -> ms_room (cmem s) (cloc s 0) = false ->
    let t := cloc s 0 in
    let r := oval Or (cev s) 0%nat in
    alloc_answer uo bo ta Or (cev s) (cmem s) (cglo s) (ms_size (cmem s) t) ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word (cmem s) (u32 t + 8) <= 65524 ->
    tree_tab (c + 1) r (cmem s') /\ ms_cap (cmem s') r = 2 * c /\ cstk s' = [r]
    /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
          ~ (48 <= a < 100) -> cmem s' a = cmem s a).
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
  destruct (same_upto_at wasm _ f E1') as (_ & rhom & T1). destruct (same_upto_at wasm _ ins E2') as (I0 & rhof & T2).
  destruct (same_upto_at wasm _ bal E3) as (B0 & rhob & T3).
  destruct (tab_at wasm ra _ E4) as [Ra0 T4]. destruct (tab_at wasm rb _ E5) as [Rb0 T5].
  unfold cmps_all in Hcm. cbv zeta in Hcm.
  apply in_map_iff in Hcm. destruct Hcm as (c' & Ec & _). injection Ec as -> Ec.
  destruct (tab_at wasm cmp _ Ec) as [C0 T6].
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz d Or fuel s tr o He Hs s' Hs'.
  exact (mset_grow_tree uo bo (tab (module_trees wasm)) tbl ins cmp bal ra rb rhof rhob T2 T3 T4 T5 T6 cmp_quiet
           I0 B0 Ra0 Rb0 C0 al dc ta Aw Td D0 Hclz rhom f d Or fuel s tr o T1 He Hs s' Hs').
Qed.

(* And there is one. *)
Theorem msets_heap_full_tree : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall t mem c loc glo ev r,
    let n := ms_size mem t in
    tree_tab c t mem -> ms_cap mem t = c -> 1 <= c -> arr_fits c t ->
    loc 0 = t -> ms_room mem t = false ->
    quiet_alloc uo bo ta mem glo n r ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word mem (u32 t + 8) <= 65524 ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ tree_tab (c + 1) r (cmem s') /\ ms_cap (cmem s') r = 2 * c
      /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
            ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm.
  destruct (msets_heap_full_runs wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta & Ta & Runs).
  destruct (msets_heap_grow_tree wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta' & Ta' & Grow).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz t mem c loc glo ev r n HT Ecap C1 Ft Ht Hroom Hq Fp Hp100 Ht100 Hab Hcap.
  destruct (tree_tab_ok c t Ft c mem ltac:(lia) HT) as [Tok Rk].
  destruct (Runs uo bo tbl Hclz t mem c (fun j => Z.to_nat (fld mem t j 48)) loc glo ev r Tok Ecap Ft Rk Ht Hroom Hq
              Fp Hp100 Ht100 Hab Hcap) as (d & Or & fuel & tr & s' & He & Sst & Sev & Hans & Ov).
  destruct d as [| d]; [destruct He |].
  pose proof (Grow uo bo tbl Hclz d Or fuel (mkC loc [] mem glo ev) tr (ONext s') He eq_refl s' eq_refl c) as R.
  cbn [cloc cmem cglo cev] in R. rewrite Ht, Ov in R.
  specialize (R HT Ecap C1 Ft Hroom Hans Fp Hp100 Ht100 Hab Hcap).
  destruct R as (T1 & Ecap' & _ & Fr).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sev |]. split; [exact T1 |]. split; [exact Ecap' | exact Fr].
Qed.

Print Assumptions msets_heap_grow_tree.
Print Assumptions msets_heap_full_tree.
