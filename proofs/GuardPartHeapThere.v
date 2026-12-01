(* Almide trust spine — THE STEPS ARE THERE: from a world, each call of a
   routine that GuardPartHeapWorld.v's `calls_from` takes as a step has an
   answer that is a state.

   `calls_from` asks of a step that the module's own execution of the call
   answered a state (`ends`), and `module_calls_world` says what every such
   chain leaves. That alone would be true of a relation no chain is in. Here
   the other half, a routine at a time: on a world, under the premises the
   step itself asks, `ends` HOLDS -- there is such an answer, with the one
   result the step names.

     there_new, there_put, there_push, there_resv, there_cat, there_alloc,
     there_drop, there_push_static, there_resv_static, there_inc
                 of the empty table, the put, the push, the routine that
                 keeps room, the join, the allocator itself, the routine
                 that gives a block up, the two list routines given a
                 static list, and the routine that takes a reference (from
                 ANY state: it asks nothing).

   So with `module_calls_world` (a world again after the step): from the
   module's start, a chain of such calls can be gone on with for as long as
   the premises of the next one hold -- the allocator's (a size with a
   class, room in memory or a growing that does not fail), and the
   object's.

   NOT SAID: that the premises hold of a module's own calls (they are of the
   state the call is made in); anything of the steps that are code. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat GuardPartRot GuardPartEval
  GuardPartRepos GuardPartBal GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardFreeRun GuardAllocRun GuardPartEvalTame
  GuardPartAllocTree GuardPartAllocRuns GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap
  GuardPartGrowHeap GuardPartMNewHeap GuardPartConcatHeap GuardPartPutFullRuns GuardPartMNewRuns
  GuardPartGrowRuns GuardPartConcatRuns GuardPartAsks GuardPartTree GuardPartTreeBal GuardPartTreeIns
  GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv GuardPartModExec GuardPartModBack GuardPartModMono
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictIns GuardPartStrictPut GuardPartStrictFull
  GuardPartDecEnd GuardPartStrictGrow GuardPartStrictConcat GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapPut GuardPartGloKept GuardPartHeapConcat GuardPartHeapGrow
  GuardPartHeapDrop GuardPartHeapList GuardPartHeapSeq GuardPartHeapStart
  GuardPartHeapDrop GuardPartInc GuardPartHeapWorld.
Import ListNotations.
Open Scope Z_scope.

Section There.

Variable wasm : list Z.
Variable al : Z.
Variable ta : list node.
Variable gl : Z.
Hypothesis Ta : tab (module_trees wasm) al = Some ta.
Hypothesis Hgl : first_gget ta = Some gl.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.
Hypothesis Hclz : clz_means uo.

Theorem there_new : forall cs f B L F mem glo os path loc ev,
  In ((f, al), true) (mnews_heap wasm cs) ->
  world B L F mem (u32 (glo gl)) os ->
  1 <= u32 (loc 0) -> 24 + 16 * (u32 (loc 0) + 1) < M32 ->
  al_ok uo Env gl path ev mem glo (mn_size (loc 0)) ->
  exists s' r, ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev /\ cstk s' = [r].
Proof using Ta Hgl Hclz.
  intros cs f B L F mem glo os path loc ev Hm (Inv & Hcn & H12 & Hos) Hcap Hsz (Hov & Hcl & Hrm).
  destruct (module_mnew_heap wasm cs f al Hm) as (ta' & gl' & Ta' & Hgl' & New).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  destruct (New uo bo tbl Env Tgt B L F path loc mem glo ev Hclz Inv Hcap Hsz Hov Hcl Hrm)
    as (c & r' & tr' & s2 & Fu & F' & HF & Sst & _).
  exists s2, r'. split; [| exact Sst].
  eexists. exists Fu, tr', (ONext s2). split; [exact (HF Fu (Nat.le_refl Fu)) | reflexivity].
Qed.

Theorem there_put : forall cs fs f dc ins cmp bal ra rb B L F mem glo os path loc ev c,
  In ((f, al, dc, ins, cmp, bal, ra, rb), true) (msets_heap wasm cs) -> In (cmp, true) (cmps_all wasm fs) ->
  world B L F mem (u32 (glo gl)) os -> In (OTab (loc 0) c) os ->
  (ms_room mem (loc 0) = false -> al_ok uo Env gl path ev mem glo (ms_size mem (loc 0))) ->
  exists s' r, ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev /\ cstk s' = [r].
Proof using Ta Hgl Hclz.
  intros cs fs f dc ins cmp bal ra rb B L F mem glo os path loc ev c Hm Hcm (Inv & Hcn & H12 & Hos) Hin Hal.
  destruct (module_put_live wasm cs fs f al dc ins cmp bal ra rb Hm Hcm) as (ta' & gl' & Ta' & Hgl' & Put).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  destruct (Hos _ Hin) as (ct & Hl & TInv & Hfit).
  destruct (Put uo bo tbl Env Tgt Hclz B L F ct (loc 0) mem c path loc glo ev
              (conj Inv (conj Hcn (conj Hl (conj TInv Hfit)))) eq_refl Hal)
    as (d' & tr' & s2 & Fu & r' & cr & L' & F' & HF & Sst & _).
  exists s2, r'. split; [| exact Sst].
  exists d', Fu, tr', (ONext s2). split; [exact (HF Fu (Nat.le_refl Fu)) | reflexivity].
Qed.

Theorem there_push : forall cs f cp dc B L F mem glo os path loc ev bs,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  world B L F mem (u32 (glo gl)) os -> In (OBytes (loc 0) bs) os ->
  (p8_full mem (loc 0) = true -> al_ok uo Env gl path ev mem glo (p8_newcap mem (loc 0))) ->
  exists s' r, ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev /\ cstk s' = [r].
Proof using Ta Hgl Hclz.
  intros cs f cp dc B L F mem glo os path loc ev bs Hm (Inv & Hcn & H12 & Hos) Hin Hal.
  destruct (module_push8_live wasm cs f al cp dc Hm) as (ta' & gl' & Ta' & Hgl' & Push).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  destruct (Hos _ Hin) as (cl & Hl & Hlen & Hfit & Hbs).
  destruct (Push uo bo tbl Env Tgt Hclz B L F cl (loc 0) bs mem path loc glo ev
              (conj Inv (conj Hcn (conj Hl (conj Hlen (conj Hfit Hbs))))) eq_refl Hal)
    as (d' & tr' & o' & s2 & Fu & r' & cr & L' & F' & HF & Hend' & Sst & _).
  exists s2, r'. split; [| exact Sst].
  exists d', Fu, tr', o'. split; [exact (HF Fu (Nat.le_refl Fu)) | exact Hend'].
Qed.

Theorem there_resv : forall cs f cp ex dc g B L F mem glo os path loc ev bs,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  world B L F mem (u32 (glo gl)) os -> In (OBytes (loc 0) bs) os ->
  (rv_short mem (loc 0) (loc 1) = true ->
     rv_shared mem (loc 0) = false /\ al_ok uo Env gl path ev mem glo (rv_newcap mem (loc 0) (loc 1))) ->
  exists s' r, ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev /\ cstk s' = [r].
Proof using Ta Hgl Hclz.
  intros cs f cp ex dc g B L F mem glo os path loc ev bs Hm (Inv & Hcn & H12 & Hos) Hin Hal.
  destruct (module_resv_live wasm cs f al cp ex dc g Hm) as (ta' & gl' & Ta' & Hgl' & Resv).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  destruct (Hos _ Hin) as (cl & Hl & Hlen & Hfit & Hbs).
  destruct (Resv uo bo tbl Env Tgt Hclz B L F cl (loc 0) bs mem path loc glo ev
              (conj Inv (conj Hcn (conj Hl (conj Hlen (conj Hfit Hbs))))) eq_refl Hal)
    as (d' & tr' & o' & s2 & Fu & r' & cr & L' & F' & HF & Hend' & Sst & _).
  exists s2, r'. split; [| exact Sst].
  exists d', Fu, tr', o'. split; [exact (HF Fu (Nat.le_refl Fu)) | exact Hend'].
Qed.

Theorem there_cat : forall fs f B L F mem glo os path loc ev oa ob xs ys,
  In (f, al, true) (concats_heap wasm fs) ->
  world B L F mem (u32 (glo gl)) os ->
  In oa os -> obytes oa = Some (loc 0, xs) -> In ob os -> obytes ob = Some (loc 1, ys) ->
  al_ok uo Env gl path ev mem glo (asked loc mem) ->
  exists s' r, ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev /\ cstk s' = [r].
Proof using Ta Hgl Hclz.
  intros fs f B L F mem glo os path loc ev oa ob xs ys Hm (Inv & Hcn & H12 & Hos) Hina Ea Hinb Eb (Hov & Hcl & Hrm).
  destruct (module_concat_heap wasm fs f al Hm) as (ta' & gl' & Ta' & Hgl' & Cat).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  destruct (obytes_readable B L mem oa (loc 0) xs (Hos _ Hina) Ea) as (Ra & _).
  destruct (obytes_readable B L mem ob (loc 1) ys (Hos _ Hinb) Eb) as (Rb & _).
  destruct (Cat uo bo tbl Env Tgt Hclz B L F path loc mem glo ev Inv Ra Rb Hov Hcl Hrm)
    as (c2 & r' & tr' & s2 & Fu & F' & HF & Sst & _).
  exists s2, r'. split; [| exact Sst].
  eexists. exists Fu, tr', (ONext s2). split; [exact (HF Fu (Nat.le_refl Fu)) | reflexivity].
Qed.

Theorem there_alloc : forall B L F mem glo os path e n,
  alloc_shape (module_trees wasm) al = true ->
  world B L F mem (u32 (glo gl)) os ->
  al_ok uo Env gl path e mem glo n ->
  exists s' r rest, ends uo bo wasm tbl Env Tgt al (floc 1 [n]) mem glo s' (e :: path) 0%nat /\ cstk s' = r :: rest.
Proof using Ta Hgl Hclz.
  intros B L F mem glo os path e n Hsh (Inv & Hcn & H12 & Hos) (Hov & Hcl & Hrm).
  destruct (alloc_heap_run wasm al Hsh) as (ta' & gl' & Ta' & Hgl' & Hrun).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  rewrite Ta in Ta'. injection Ta' as <-.
  destruct (Hrun uo bo (Env (e :: path)) B L F mem glo n Hclz Inv Hov Hcl Hrm)
    as (c & r' & A & gA & F' & Hto & _).
  destruct Hto as (fuel & tra & oa & sa & rest' & Ra & Tm & Out & Sa & _).
  assert (He' : exec_s uo bo (tab (module_trees wasm)) Env 1 (e :: path) al (Env (e :: path)) fuel
                  (mkC (floc 1 [n]) [] mem glo 0%nat) tra oa).
  { cbn [exec_s]. exists ta. split; [exact Ta |]. split; [exact Ra |].
    split; [intros q y _ _; apply agree_refl |].
    intros q x np nr y Hc0 Hy. exfalso. exact (Tm q x np nr y Hc0 Hy). }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1 (e :: path) al (Env (e :: path)) fuel _
              tra oa sa He' Out) as (Fu & HF).
  exists sa, r', rest'. split; [| exact Sa].
  exists 1%nat, Fu, tra, oa. split; [exact (HF Fu (Nat.le_refl Fu)) | exact (outst_end oa sa Out)].
Qed.

Theorem there_drop : forall dc B L F mem glo os path loc ev o,
  dec_shape (module_trees wasm) dc = true ->
  world B L F mem (u32 (glo gl)) os ->
  In o os -> olive o = true -> loc 0 = optr o ->
  exists s', ends uo bo wasm tbl Env Tgt dc loc mem glo s' path ev.
Proof using Hclz.
  intros dc B L F mem glo os path loc ev o Hd (Inv & Hcn & H12 & Hos) Hin Hv El.
  destruct (obj_blk B L mem o (Hos o Hin) Hv) as (cq & Hl0). rewrite <- El in Hl0.
  destruct (module_dec_heap wasm dc Hd) as (gd & _ & Dec).
  destruct (Dec uo bo tbl Env Tgt Hclz B L F cq (u32 (glo gl)) path loc mem glo ev Inv Hcn Hl0)
    as (d' & tr' & o' & s2 & Fu & F' & HF & Hend' & _).
  exists s2. exists d', Fu, tr', o'. split; [exact (HF Fu (Nat.le_refl Fu)) | exact Hend'].
Qed.

Theorem there_drop_static : forall dc gd path loc mem glo ev,
  dec_shape (module_trees wasm) dc = true -> floor_of wasm dc gd -> rv_below glo gd (loc 0) = true ->
  exists s', ends uo bo wasm tbl Env Tgt dc loc mem glo s' path ev.
Proof.
  intros dc gd path loc mem glo ev Hd Hfl Hb.
  destruct (module_dec_below wasm dc Hd) as (gd' & Fl' & Runs).
  pose proof (floor_one wasm dc gd' gd Fl' Hfl) as ->.
  destruct (Runs uo bo tbl Env Tgt path loc mem glo ev Hb) as (d' & tr' & o' & s2 & Fu & HF & Hend' & _).
  exists s2. exists d', Fu, tr', o'. split; [exact (HF Fu (Nat.le_refl Fu)) | exact Hend'].
Qed.

Theorem there_inc : forall ic path loc mem glo ev,
  inc_shape (module_trees wasm) ic = true ->
  exists s', ends uo bo wasm tbl Env Tgt ic loc mem glo s' path ev.
Proof.
  intros ic path loc mem glo ev Hi.
  destruct (module_inc_runs wasm ic Hi) as (gi & _ & Runs).
  destruct (Runs uo bo tbl Env Tgt path loc mem glo ev) as (d' & tr' & o' & s2 & Fu & HF & Hend' & _).
  exists s2. exists d', Fu, tr', o'. split; [exact (HF Fu (Nat.le_refl Fu)) | exact Hend'].
Qed.

Theorem there_push_static : forall cs f cp dc gd B L F mem glo os path loc ev bs,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) -> floor_of wasm dc gd ->
  world B L F mem (u32 (glo gl)) os -> In (OStat (loc 0) bs) os ->
  u32 (loc 0) + 16 <= B -> rv_below glo gd (loc 0) = true ->
  p8_full mem (loc 0) = true ->
  Z.of_nat (length bs) <= p8_cap mem (loc 0) -> p8_cap mem (loc 0) <= 65524 ->
  al_ok uo Env gl path ev mem glo (p8_newcap mem (loc 0)) ->
  exists s' r, ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev /\ cstk s' = [r].
Proof using Ta Hgl Hclz.
  intros cs f cp dc gd B L F mem glo os path loc ev bs Hm Hfl (Inv & Hcn & H12 & Hos) Hin Hl16 Hbelow Hfull Hlc
         Hcap65 (Hov & Hcl & Hrm).
  destruct (module_push8_static_heap wasm cs f al cp dc Hm) as (ta' & gl' & gd' & Ta' & Hgl' & Fl' & Push).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  pose proof (floor_one wasm dc gd gd' Hfl Fl') as <-.
  destruct (Hos _ Hin) as (H100 & Hend & Hlen & Hbs).
  assert (Ul : u32 (p8_len mem (loc 0)) = Z.of_nat (length bs)) by (unfold p8_len; rewrite word_u32; exact Hlen).
  destruct (Push uo bo tbl Env Tgt Hclz B L F path loc mem glo ev Inv Hcn H100 Hl16
              ltac:(rewrite Ul; exact Hend) Hbelow Hfull ltac:(rewrite Ul; exact Hlc) Hcap65 Hov Hcl Hrm)
    as (c2 & r' & d' & tr' & s2 & Fu & F' & HF & Sst & _).
  exists s2, r'. split; [| exact Sst].
  exists d', Fu, tr', (ONext s2). split; [exact (HF Fu (Nat.le_refl Fu)) | reflexivity].
Qed.

Theorem there_resv_static : forall cs f cp ex dc g gd B L F mem glo os path loc ev bs,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) -> floor_of wasm dc gd ->
  world B L F mem (u32 (glo gl)) os -> In (OStat (loc 0) bs) os ->
  u32 (loc 0) + 16 <= B -> rv_below glo g (loc 0) = true -> rv_below glo gd (loc 0) = true ->
  rv_short mem (loc 0) (loc 1) = true ->
  Z.of_nat (length bs) <= rv_cap mem (loc 0) -> rv_cap mem (loc 0) <= 65524 ->
  al_ok uo Env gl path ev mem glo (rv_newcap mem (loc 0) (loc 1)) ->
  exists s' r, ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev /\ cstk s' = [r].
Proof using Ta Hgl Hclz.
  intros cs f cp ex dc g gd B L F mem glo os path loc ev bs Hm Hfl (Inv & Hcn & H12 & Hos) Hin Hl16 Hbelow Hbelowd
         Hshort Hlc Hcap65 (Hov & Hcl & Hrm).
  destruct (module_resv_static_heap wasm cs f al cp ex dc g Hm) as (ta' & gl' & gd' & Ta' & Hgl' & Fl' & Resv).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as <-.
  pose proof (floor_one wasm dc gd gd' Hfl Fl') as <-.
  destruct (Hos _ Hin) as (H100 & Hend & Hlen & Hbs).
  assert (Ul : u32 (rv_len mem (loc 0)) = Z.of_nat (length bs)) by (unfold rv_len; rewrite word_u32; exact Hlen).
  destruct (Resv uo bo tbl Env Tgt Hclz B L F path loc mem glo ev Inv Hcn H100 Hl16
              ltac:(rewrite Ul; exact Hend) Hbelow Hbelowd Hshort ltac:(rewrite Ul; exact Hlc) Hcap65 Hov Hcl Hrm)
    as (c2 & r' & d' & tr' & s2 & Fu & F' & HF & Sst & _).
  exists s2, r'. split; [| exact Sst].
  exists d', Fu, tr', (ONext s2). split; [exact (HF Fu (Nat.le_refl Fu)) | reflexivity].
Qed.

End There.

Print Assumptions there_new.
Print Assumptions there_put.
Print Assumptions there_push.
Print Assumptions there_resv.
Print Assumptions there_cat.
Print Assumptions there_alloc.
Print Assumptions there_drop.
Print Assumptions there_push_static.
Print Assumptions there_resv_static.
Print Assumptions there_inc.
Print Assumptions there_drop_static.
