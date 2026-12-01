(* Almide trust spine — the keyed table: one invariant, from the empty table
   through every put.

     tab_inv c t m   the table at `t` in memory `m` is GuardPartTreeTab.v's
                     `tree_tab c` (its root word holds a tree of the slots
                     1 .. c, each once, every height word the height; the
                     count word is `c`), its count is no greater than its
                     room, its room is at least one, and its room's slots
                     lie in the address space.

   Of a module's own functions the kernel's lists answer `true` for:

     mnews_heap_inv      the routine that makes an empty table, the
                         allocator's run a quiet one of its own tree: THERE
                         IS an execution that follows its calls, and it ends
                         in `tab_inv 0` at the block answered.
     msets_string_room_inv
                         a put on a `tab_inv c` with room: there is an
                         execution, and it ends in `tab_inv (c + 1)` at the
                         same address.
     msets_heap_full_inv a put on a `tab_inv c` without room, the
                         allocator's run a quiet one and its block apart
                         from the table: there is an execution, and it ends
                         in `tab_inv (c + 1)` at the new block.

   No premise on the child words is left: "the child words come to no
   cycle" (GuardPartInsRuns.v, GuardPartPutRuns.v, GuardPartPutFullRuns.v)
   follows from `tab_inv`, and `tab_inv` is kept. That EVERY execution ends
   so: GuardPartTreeTab.v's `msets_string_room_keeps`, GuardPartTreeGrow.v's
   `msets_heap_grow_tree`, `mnew_tree_made` here.

   NOT SAID: the allocator's premises (a quiet run; the block answered apart
   from the table and in the address space) -- premises here; theorems on a
   heap in the invariant: GuardPartHeap.v and the GuardPartHeap files after
   it; that the room asked of the empty table is at least one (the
   callers' premise, GuardPartRoomAsk.v); order and balance of the tree. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat Permutation.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartPutHeap GuardPartMNewHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow.
Import ListNotations.
Open Scope Z_scope.

Definition tab_inv (c t : Z) (m : Z -> Z) : Prop :=
  tree_tab c t m /\ c <= ms_cap m t /\ 1 <= ms_cap m t /\ arr_fits (ms_cap m t) t.

(* ── the empty table ── *)

Section New.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* Every execution of the routine that ends: the tree of no slot, at the
   block it returns. *)
Theorem mnew_tree_made : forall rho fm al d Or fuel s tr o,
  trees fm = Some (repos rho (mnew_tree al)) ->
  exec_r uo bo trees tbl (S d) fm Or fuel s tr o -> cstk s = [] ->
  forall s', outst o s' ->
  forall r, cstk s' = [r] -> u32 r + 52 <= M32 -> tree_tab 0 r (cmem s').
Proof.
  intros rho fm al d Or fuel s tr1 o Hm He Hs s' Hs' r Hr HB.
  destruct (exec_r_repos uo bo trees tbl rho (mnew_tree al) d fm Or fuel s tr1 o Hm eq_refl He)
    as (tr & Hrun & _).
  pose proof (mnew_ends uo bo Or al fuel s tr o Hrun Hs s' Hs') as P.
  unfold mnew_post in P. cbv zeta in P.
  destruct P as (_ & _ & _ & _ & Hstk & Hmem & _).
  rewrite Hstk in Hr. injection Hr as Hr. rewrite Hr in Hmem.
  rewrite Hmem. apply tree_new. exact HB.
Qed.

End New.

Print Assumptions mnew_tree_made.

Theorem mnews_heap_inv : forall wasm cs f al,
  In ((f, al), true) (mnews_heap wasm cs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl loc mem glo ev r,
    let cap := loc 0 in
    quiet_alloc uo bo ta mem glo (mn_size cap) r ->
    1 <= u32 cap -> arr_fits (u32 cap) r ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S ev
      /\ tab_inv 0 r (cmem s') /\ ms_cap (cmem s') r = u32 cap
      /\ (forall a, ~ inblock (u32 cap) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (48 <= a < 100) ->
            cmem s' a = mem a).
Proof.
  intros wasm cs f al H.
  destruct (mnews_heap_runs wasm cs f al H) as (ta & Ta & Runs).
  exists ta. split; [exact Ta |].
  unfold mnews_heap in H.
  apply in_map_iff in H. destruct H as ([f' al'] & E & _). injection E as -> -> E.
  apply andb_true_iff in E. destruct E as [E1 _].
  assert (Hw : In ((f, al), true) (mnews_all wasm [(f, al)]))
    by (apply one_b_in; [eexists; reflexivity | exact E1]).
  unfold mnews_all in Hw. cbv zeta in Hw.
  apply in_map_iff in Hw. destruct Hw as ([f' al'] & E & _). injection E as -> -> E.
  destruct (same_upto_at wasm _ f E) as (_ & rho & T1).
  intros uo bo tbl loc mem glo ev r cap Hq Hcap HB. subst cap.
  destruct (Runs uo bo tbl loc mem glo ev r Hq Hcap HB) as (d & Or & fuel & tr & s' & He & Sst & Sev & TR & Ecap & Fr).
  pose proof (u32_range r) as Br. pose proof HB as HB'. unfold arr_fits in HB'.
  pose proof (mnew_tree_made uo bo (tab (module_trees wasm)) tbl rho f al d Or fuel _ tr _ T1 He eq_refl s' eq_refl
                r Sst ltac:(lia)) as TT.
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sev |].
  split; [| split; [exact Ecap | exact Fr]].
  split; [exact TT |]. rewrite Ecap. split; [lia | split; [exact Hcap | exact HB]].
Qed.

(* ── a put with room ── *)

Theorem msets_string_room_inv : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  forall uo bo tbl mem c loc glo ev,
    tab_inv c (loc 0) mem -> ms_room mem (loc 0) = true ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [loc 0] /\ cglo s' = glo /\ cev s' = S ev
      /\ tab_inv (c + 1) (loc 0) (cmem s')
      /\ (forall a, ~ inblock (ms_cap mem (loc 0)) (loc 0) a -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl mem c loc glo ev (HT & Hle & H1 & HB) Hr.
  destruct (msets_string_room_tree wasm cs fs f al dc ins cmp bal ra rb H Hcm uo bo tbl mem c loc glo ev HT HB Hr)
    as (d & Or & fuel & tr & s' & He & Es & Eg & Ee & T1 & K1 & Fr).
  pose proof HT as HT0. destruct HT0 as (_ & _ & _ & _ & _ & _ & Cn).
  destruct (room_count c _ _ Cn Hr) as [Hc0 Hc1].
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Es |]. split; [exact Eg |]. split; [exact Ee |]. split; [| exact Fr].
  split; [exact T1 |]. rewrite K1. split; [exact Hc1 | split; [exact H1 | exact HB]].
Qed.

(* ── a put without room ── *)

Lemma full_count : forall c t m, tab_inv c t m -> ms_room m t = false -> ms_cap m t = c /\ 1 <= c.
Proof.
  intros c t m ((_ & _ & _ & _ & _ & _ & Cn) & Hle & H1 & _) Hr.
  unfold ms_room, ms_count in Hr. rewrite Cn in Hr.
  pose proof (word_range m (u32 t + 28)) as Bc. rewrite Cn in Bc.
  pose proof (word_range m (u32 t + 32)) as Bk. fold (ms_cap m t) in Bk.
  apply Z.ltb_ge in Hr. unfold u32 in Hr. rewrite !Z.mod_small in Hr by lia. lia.
Qed.

Theorem msets_heap_full_inv : forall wasm cs fs f al dc ins cmp bal ra rb,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta,
  tab (module_trees wasm) al = Some ta /\
  forall uo bo tbl, clz_means uo ->
  forall t mem c loc glo ev r,
    let n := ms_size mem t in
    tab_inv c t mem -> loc 0 = t -> ms_room mem t = false ->
    quiet_alloc uo bo ta mem glo n r ->
    arr_fits (2 * c) r -> 100 <= u32 r -> 100 <= u32 t ->
    (u32 r + 36 + 16 * (2 * c + 1) <= u32 t \/ u32 t + 36 + 16 * (c + 1) <= u32 r) ->
    word mem (u32 t + 8) <= 65524 ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r] /\ cev s' = S (S (S ev))
      /\ tab_inv (c + 1) r (cmem s')
      /\ (forall a, ~ inblock (2 * c) r a -> ~ (u32 r <= a < u32 r + 12) -> ~ (u32 t + 12 <= a < u32 t + 16) ->
            ~ (48 <= a < 100) -> cmem s' a = mem a).
Proof.
  intros wasm cs fs f al dc ins cmp bal ra rb H Hcm.
  destruct (msets_heap_full_tree wasm cs fs f al dc ins cmp bal ra rb H Hcm) as (ta & Ta & Full).
  exists ta. split; [exact Ta |].
  intros uo bo tbl Hclz t mem c loc glo ev r n Inv Ht Hroom Hq Fp Hp100 Ht100 Hab Hcap. subst n.
  destruct (full_count c t mem Inv Hroom) as [Ecap C1].
  pose proof Inv as Inv0. destruct Inv0 as (HT & _ & _ & HB). rewrite Ecap in HB.
  destruct (Full uo bo tbl Hclz t mem c loc glo ev r HT Ecap C1 HB Ht Hroom Hq Fp Hp100 Ht100 Hab Hcap)
    as (d & Or & fuel & tr & s' & He & Sst & Sev & T1 & Ecap' & Fr).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact Sev |]. split; [| exact Fr].
  split; [exact T1 |]. rewrite Ecap'. split; [lia | split; [lia | exact Fp]].
Qed.

Print Assumptions mnews_heap_inv.
Print Assumptions msets_string_room_inv.
Print Assumptions msets_heap_full_inv.
