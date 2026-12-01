(* Almide trust spine — the heap's invariant is not empty and it carries from
   one routine's end to the next routine's start.

   GuardPartHeapNew.v and GuardPartHeapPut.v each say of one routine: from a
   heap in the invariant, the module's own execution ends with the heap in
   the invariant. Two things were left unsaid there, and are shown here:

     heap_empty               there is a heap the invariant holds of: no
                              block live, every class's list empty (the list
                              heads read 0), the frontier at the base.
     module_new_then_put_heap the end of one is a start of the next: a table
                              made on a heap in the invariant is a live
                              block the table lies inside, so the routine
                              that puts a key runs on it from the state the
                              first routine ended in -- and ends with the
                              table invariant one key on, the heap in the
                              invariant, every byte of every block that
                              was live before the two as it was, and the
                              live blocks' counts at least one if they were
                              (GuardPartHeapCount.v).

   NOT SAID: that a module's memory at its start is such a heap (the list
   heads zero, the frontier's global at or above 100): that is of the data
   segments and the globals' initial values, which no theorem here reads. *)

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
  GuardPartTree GuardPartTreeBal GuardPartTreeIns GuardPartTreeTab GuardPartTreeGrow GuardPartTreeInv
  GuardPartModExec GuardPartModBack GuardPartStrictNew GuardPartStrictBal GuardPartStrictIns GuardPartStrictPut
  GuardPartStrictFull GuardPartHeap GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapPut.
Import ListNotations.
Open Scope Z_scope.

Theorem heap_empty : forall B m, 100 <= B -> B < M32 ->
  (forall c, 0 <= c < 13 -> word m (hslot c) = 0) ->
  heap_inv B (fun _ => False) (fun _ => []) m B.
Proof.
  intros B m HB HM Hz.
  split; [exact HB |]. split; [lia |]. split; [exact HM |].
  split; [intros b [[] | [_ []]] |].
  split; [intros b b' [[] | [_ []]] |].
  split; [intros b [] |].
  split; [intros c Hc; split; [constructor | cbn [chain]; exact (Hz c Hc)] |].
  intros b [].
Qed.

(* Two theorems that each name the frontier's global of one function of one
   module name one global. *)
Lemma one_frontier : forall (MT : list (Z * list node)) al ta ta' gl gl',
  tab MT al = Some ta -> first_gget ta = Some gl ->
  tab MT al = Some ta' -> first_gget ta' = Some gl' -> gl = gl'.
Proof.
  intros MT al ta ta' gl gl' T G T' G'. rewrite T in T'. injection T' as <-.
  rewrite G in G'. injection G' as <-. reflexivity.
Qed.

Theorem module_new_then_put_heap : forall wasm csn fn al csp fs fp alp dc ins cmp bal ra rb,
  In ((fn, al), true) (mnews_heap wasm csn) ->
  In ((fp, alp, dc, ins, cmp, bal, ra, rb), true) (msets_whole wasm csp) -> In (cmp, true) (cmps_all wasm fs) ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo tbl Env Tgt B L F path loc mem glo ev, clz_means uo ->
    heap_inv B L F mem (u32 (glo gl)) ->
    1 <= u32 (loc 0) -> 24 + 16 * (u32 (loc 0) + 1) < M32 ->
    al_over (mn_size (loc 0)) = false -> al_classed uo (al_sz (mn_size (loc 0))) = true ->
    (al_head uo mem (al_sz (mn_size (loc 0))) = 0 ->
       al_wrap uo (glo gl) (al_sz (mn_size (loc 0))) = false
       /\ al_short uo (oval (Env (ev :: path)) 0%nat 0%nat) (glo gl) (al_sz (mn_size (loc 0))) = false) ->
    exists c r tr s1 Fu F1,
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 2 fuel path fn (mkC loc [] mem glo ev)
         = Some (tr, ONext s1))
      /\ cstk s1 = [r]
      /\ forall path2 loc2 ev2, loc2 0 = r ->
           exists d tr2 s2 Fu2,
             (forall fuel, (Fu2 <= fuel)%nat ->
                mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path2 fp
                     (mkC loc2 [] (cmem s1) (cglo s1) ev2) = Some (tr2, ONext s2))
             /\ cstk s2 = [r] /\ tab_inv 1 r (cmem s2)
             /\ heap_inv B (fun x => x = (u32 r, c) \/ L x) F1 (cmem s2) (u32 (cglo s2 gl))
             /\ (forall b a, L b -> fst b <= a < bend b -> cmem s2 a = mem a)
             /\ (counted L mem -> counted (fun x => x = (u32 r, c) \/ L x) (cmem s2)).
Proof.
  intros wasm csn fn al csp fs fp alp dc ins cmp bal ra rb Hn Hp Hcm.
  destruct (module_mnew_heap wasm csn fn al Hn) as (ta & gl & Ta & Hgl & New).
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo tbl Env Tgt B L F path loc mem glo ev Hclz Inv Hcap Hsz Hov Hcl Hrm.
  destruct (New uo bo tbl Env Tgt B L F path loc mem glo ev Hclz Inv Hcap Hsz Hov Hcl Hrm)
    as (c & r & tr & s1 & Fu & F1 & HF & Sst & TInv & Ecap & Hc & Hin & _ & Inv1 & Hlive & Hkeep & Hcn1).
  exists c, r, tr, s1, Fu, F1. split; [exact HF |]. split; [exact Sst |].
  intros path2 loc2 ev2 E0.
  pose proof (bsz_range c Hc) as Bc. pose proof (u32_in (loc 0)) as Rcap.
  assert (Hroom : ms_room (cmem s1) (loc2 0) = true).
  { rewrite E0. pose proof TInv as ((_ & _ & _ & _ & _ & _ & Cn) & _).
    unfold ms_room, ms_count. rewrite Cn, Ecap. apply Z.ltb_lt. change (u32 0) with 0.
    rewrite (u32_id (u32 (loc 0))) by exact Rcap. lia. }
  destruct (module_put_room_heap wasm csp fs fp alp dc ins cmp bal ra rb Hp Hcm uo bo tbl Env Tgt B
              (fun x => x = (u32 r, c) \/ L x) F1 (u32 (cglo s1 gl)) c path2 (cmem s1) 0 loc2 (cglo s1) ev2
              Inv1 ltac:(left; rewrite E0; reflexivity) ltac:(rewrite E0, Ecap; exact Hin)
              ltac:(rewrite E0; exact TInv) Hroom)
    as (d & tr2 & s2 & Fu2 & HF2 & Sst2 & Sg2 & TInv2 & _ & Inv2 & Hkeep2 & Hcn2).
  exists d, tr2, s2, Fu2. split; [exact HF2 |]. split; [rewrite Sst2; rewrite E0; reflexivity |].
  split; [rewrite E0 in TInv2; exact TInv2 |].
  split; [rewrite Sg2; exact Inv2 |].
  split; [| intros Hcn; exact (Hcn2 (Hcn1 Hcn))].
  intros b a Hb Ha.
  pose proof (Hlive b Hb) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
  rewrite (Hkeep2 b a (or_intror Hb)); [exact (Hkeep b a Hb Ha) | | exact Ha].
  rewrite E0. intros E. subst b. cbn [fst snd] in Ob. lia.
Qed.

Print Assumptions heap_empty.
Print Assumptions one_frontier.
Print Assumptions module_new_then_put_heap.
