(* Almide trust spine — joining two strings: THERE IS an execution that
   follows its call of the allocator, and the string it ends with.

   GuardPartConcatHeap.v says what any execution leaves when the allocator's
   answer is the end of a quiet run. Here such an execution is shown to be
   there. The routine has two loops (it copies short strings byte by byte),
   so its run is built piece by piece (GuardPartFuel.v):

     ends ns s          the list `ns` has a run from `s` that ends at its end.
     phase_ends         one copy (GuardPartConcat.v's `phase`), from ANY
                        locals and memory, on either arm: it has a run that
                        ends at its end with an empty stack, the globals and
                        the count of answers as they were -- the byte loop
                        ends because its source address rises to its end
                        address, or is at or past it from the start.
     concat_halts       so the routine's tree, from an empty stack, whatever
                        the answer to its call, has a run that ends at its
                        end.
     concat_call_only   every event of a run of it at the call's byte is the
                        state the two lengths' reading leaves: the size asked
                        on the stack, memory, the globals and the count of
                        answers as the routine was entered (the call is come
                        to once).
     concat_quiet_runs  when SOME run of the allocator's tree from the memory
                        and the globals entered, the size the routine asks in
                        its first local, comes to no call, no growing of
                        memory and no loop and ends with `r` on its stack
                        (GuardPartPutFullRuns.v's `quiet_alloc`): there is an
                        execution of the routine that follows its call --
                        that run -- and ends in a state, the answer `r`.
     concats_heap_runs  of a module's function: a row `true` of
                        GuardPartConcatHeap.v's list `concats_heap`.
     concats_heap_made  ... and THE STRING THAT EXECUTION ENDS WITH, under the
                        geometry of GuardPartConcatHeap.v's theorem: the
                        first string's bytes and then the second's as the
                        memory entered had them, and no byte of the memory
                        entered changed but the block's and the list heads at
                        48..99.
     concats_heap_bump  the same with the allocator's run shown to be there
                        (GuardPartGrowRuns.v's `bump_quiet`), `r` the
                        frontier.

   NOT SAID: that the block the allocator answers is apart from the two
   strings (the geometry is a premise) or from any other live block; that the
   allocator's run off a class's list is there; what the block's header
   holds. *)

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
  GuardPartGrowRuns GuardPartConcat GuardPartConcatHeap.
Import ListNotations.
Open Scope Z_scope.

Section Runs.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* ── lists that have a run to their end ── *)

Definition ends (ns : list node) (s : cst) : Prop :=
  exists f t s', run uo bo O f ns s = (t, ONext s').

Lemma ends_nil : forall s, ends [] s.
Proof. intros s. exists 1%nat, [], s. reflexivity. Qed.

Lemma ends_free : forall pre rest s t1 s1,
  loopfree pre = true -> evals uo bo O pre s = (t1, ONext s1) -> ends rest s1 -> ends (pre ++ rest) s.
Proof.
  intros pre rest s t1 s1 Hl Ev (f & t2 & s' & Er).
  destruct (run_free_then uo bo O pre rest s t1 s1 f t2 _ Hl Ev Er ltac:(discriminate)) as (F & tr & E).
  exists F, tr, s'. exact E.
Qed.

Lemma ends_if : forall pos he thn els rest loc c mem glo ev f t loc' mem',
  run uo bo O f (if u32 c =? 0 then els else thn) (mkC loc [] mem glo ev)
  = (t, ONext (mkC loc' [] mem' glo ev)) ->
  ends rest (mkC loc' [] mem' glo ev) ->
  ends (NIf pos false he thn els :: rest) (mkC loc [c] mem glo ev).
Proof.
  intros pos he thn els rest loc c mem glo ev f t loc' mem' Ea (f' & t2 & s' & Er).
  assert (Hrest : forall s1, leave false [] (ONext (mkC loc' [] mem' glo ev)) = ONext s1 ->
            exists f2 t3 o2, run uo bo O f2 rest s1 = (t3, o2) /\ o2 <> OFuel).
  { intros s1 E1. cbn in E1. injection E1 as <-. exists f', t2, (ONext s'). split; [exact Er | discriminate]. }
  destruct (run_if_then uo bo O pos false he thn els rest loc c [] mem glo ev f t _ Ea ltac:(discriminate) Hrest)
    as (FI & trI & o' & EI & Ho' & Hm).
  cbn in Hm. destruct Hm as (f2 & t3 & Er').
  destruct (run_one uo bo O f' f2 rest _ t2 _ t3 o' Er ltac:(discriminate) Er' Ho') as (_ & <-).
  exists FI, trI, s'. exact EI.
Qed.

Lemma ends_call : forall pos c rest loc v mem glo ev,
  ends rest (mkC loc [oval O ev 0%nat] (omem O ev) (oglo O ev) (S ev)) ->
  ends (NCall pos c 1 1 :: rest) (mkC loc [v] mem glo ev).
Proof.
  intros pos c rest loc v mem glo ev (f & t & s' & E).
  exists (S f). eexists. exists s'.
  cbn [run node_run cstk cloc cmem cglo cev length Nat.leb]. unfold results. cbn [seq map skipn app].
  rewrite E. reflexivity.
Qed.

(* ══ ONE COPY ══════════════════════════════════════════════════════════ *)

Section Phase.

Variable p : nat.
Variable x : Z.

Ltac ph_norm :=
  cbv beta iota zeta delta [evals eval1 GuardPartConcat.loop_body plains_of GuardPartConcat.segA
    GuardPartConcat.segL1 GuardPartConcat.segL2 GuardPartConcat.segM
    node_run no_body pstep1 snd fst cstk cloc cmem
    cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at
    arity results app map seq skipn firstn length Nat.leb upd_loc orb andb].

Lemma body_done : forall loc mem glo ev,
  (u32 (loc 6) <? u32 (loc 7)) = false ->
  exists t, evals uo bo O (GuardPartConcat.loop_body p) (mkC loc [] mem glo ev) = (t, OBr 1 (mkC loc [] mem glo ev)).
Proof.
  intros loc mem glo ev. ph_norm. intros H. rewrite H. cbv beta iota. change (u32 1) with 1. cbv beta iota.
  eexists. reflexivity.
Qed.

Lemma body_more : forall loc mem glo ev,
  (u32 (loc 6) <? u32 (loc 7)) = true ->
  exists t loc' mem', evals uo bo O (GuardPartConcat.loop_body p) (mkC loc [] mem glo ev)
                      = (t, OBr 0 (mkC loc' [] mem' glo ev))
    /\ loc' 7 = loc 7 /\ loc' 6 = (u32 (loc 6) + u32 1) mod M32.
Proof.
  intros loc mem glo ev. ph_norm. intros H. rewrite H. cbv beta iota. change (u32 0) with 0. cbv beta iota.
  eexists. eexists. eexists. split; [reflexivity |]. split; reflexivity.
Qed.

Lemma seg_m_eval : forall loc mem glo ev,
  exists t mem', evals uo bo O (plains_of (GuardPartConcat.segM p x)) (mkC loc [] mem glo ev)
                 = (t, ONext (mkC loc [] mem' glo ev)).
Proof. intros. ph_norm. eexists. eexists. reflexivity. Qed.

Lemma seg_a_eval : forall loc mem glo ev,
  exists t loc', evals uo bo O (plains_of (GuardPartConcat.segA p x)) (mkC loc [] mem glo ev)
                 = (t, ONext (mkC loc' [] mem glo ev)).
Proof. intros. ph_norm. eexists. eexists. reflexivity. Qed.

Section Loop.
Variable glo0 : Z -> Z.
Variable ev0 : nat.

(* `k` rounds are left: none when the source address is at or past the end
   address, else the end address is `k` above it. *)
Definition linv (k : nat) (s : cst) : Prop :=
  exists loc mem, s = mkC loc [] mem glo0 ev0
    /\ match k with
       | 0%nat => u32 (loc 7) <= u32 (loc 6)
       | S _ => u32 (loc 7) = u32 (loc 6) + Z.of_nat k
       end.

Definition lout (o : outcome) : Prop := exists loc mem, o = OBr 0 (mkC loc [] mem glo0 ev0).

Lemma loop_runs : forall k s, linv k s ->
  exists f tr o, run uo bo O f [NLoop (p + 11) false (GuardPartConcat.loop_body p)] s = (tr, o)
                 /\ lout o /\ o <> OFuel.
Proof.
  apply (loop_forward uo bo O (p + 11)%nat false (GuardPartConcat.loop_body p) linv lout eq_refl).
  - intros s (loc & mem & -> & H). cbn [with_stk cstk].
    destruct (body_done loc mem glo0 ev0) as (t & Eb).
    { apply Z.ltb_ge. lia. }
    exists t, (OBr 1 (mkC loc [] mem glo0 ev0)). split; [exact Eb |]. split; [intros s1; discriminate |].
    split; [discriminate |]. exists loc, mem. reflexivity.
  - intros k s (loc & mem & -> & H). cbn [with_stk cstk].
    pose proof (Z.mod_pos_bound (loc 7) M32 ltac:(unfold M32; lia)) as B7. fold (u32 (loc 7)) in B7.
    pose proof (Z.mod_pos_bound (loc 6) M32 ltac:(unfold M32; lia)) as B6. fold (u32 (loc 6)) in B6.
    destruct (body_more loc mem glo0 ev0) as (t & loc' & mem' & Eb & M7 & M6).
    { apply Z.ltb_lt. lia. }
    exists t, (mkC loc' [] mem' glo0 ev0). split; [exact Eb |].
    exists loc', mem'. split; [reflexivity |].
    assert (E : u32 (loc' 6) = u32 (loc 6) + 1).
    { rewrite M6. change (u32 1) with 1. unfold u32 at 1. rewrite Z.mod_mod by (unfold M32; lia).
      apply Z.mod_small. lia. }
    destruct k as [| k]; rewrite M7, E; lia.
Qed.

End Loop.

(* The arm the copy takes, from an empty stack. *)
Lemma arm_runs : forall loc mem glo ev c,
  exists f t loc' mem',
    run uo bo O f (if u32 c =? 0 then plains_of (GuardPartConcat.segM p x) else GuardPartConcat.small p x)
        (mkC loc [] mem glo ev)
    = (t, ONext (mkC loc' [] mem' glo ev)).
Proof.
  intros loc mem glo ev c. destruct (u32 c =? 0).
  - destruct (seg_m_eval loc mem glo ev) as (t & mem' & Ev).
    exists (S (wts (plains_of (GuardPartConcat.segM p x)))), t, loc, mem'.
    rewrite (evals_run uo bo O (S (wts (plains_of (GuardPartConcat.segM p x))))
               (plains_of (GuardPartConcat.segM p x)) _ eq_refl (Nat.lt_succ_diag_r _)).
    exact Ev.
  - destruct (seg_a_eval loc mem glo ev) as (t1 & loc1 & Epre).
    assert (Hinv : linv glo ev (Z.to_nat (u32 (loc1 7) - u32 (loc1 6))) (mkC loc1 [] mem glo ev)).
    { exists loc1, mem. split; [reflexivity |].
      destruct (Z.to_nat (u32 (loc1 7) - u32 (loc1 6))) eqn:Ek; lia. }
    destruct (loop_runs glo ev _ _ Hinv) as (fL & tL & oL & EL & (loc2 & mem2 & ->) & HoL).
    assert (Hrest : forall s1, leave false (cstk (mkC loc1 [] mem glo ev)) (OBr 0 (mkC loc2 [] mem2 glo ev)) = ONext s1 ->
              exists f' t2 o2, run uo bo O f' [] s1 = (t2, o2) /\ o2 <> OFuel).
    { intros s1 _. exists 1%nat, [], (ONext s1). split; [reflexivity | discriminate]. }
    destruct (run_block_then uo bo O (p + 9)%nat false [NLoop (p + 11) false (GuardPartConcat.loop_body p)] []
                (mkC loc1 [] mem glo ev) fL tL _ EL HoL Hrest)
      as (FB & trB & o' & EB & Ho' & Hm).
    cbn in Hm. destruct Hm as (f' & t2 & Er).
    destruct f' as [|f']; [cbn [run] in Er; injection Er as _ <-; exfalso; exact (Ho' eq_refl) |].
    cbn [run] in Er. injection Er as _ <-.
    destruct (run_free_then uo bo O (plains_of (GuardPartConcat.segA p x))
                [NBlock (p + 9) false [NLoop (p + 11) false (GuardPartConcat.loop_body p)]]
                (mkC loc [] mem glo ev) t1 (mkC loc1 [] mem glo ev) FB trB _ eq_refl Epre EB Ho')
      as (F & tr & E).
    exists F, tr, loc2, mem2. exact E.
Qed.

Lemma phase_ends : forall rest loc c mem glo ev,
  (forall loc' mem', ends rest (mkC loc' [] mem' glo ev)) ->
  ends (GuardPartConcat.phase p x :: rest) (mkC loc [c] mem glo ev).
Proof.
  intros rest loc c mem glo ev Hr.
  destruct (arm_runs loc mem glo ev c) as (f & t & loc' & mem' & Ea).
  exact (ends_if p true _ _ rest loc c mem glo ev f t loc' mem' Ea (Hr loc' mem')).
Qed.

End Phase.

(* ══ THE ROUTINE ═══════════════════════════════════════════════════════ *)

Variable c : Z.

Ltac sg_norm :=
  cbv beta iota zeta delta [evals eval1 plains_of GuardPartConcat.segH GuardPartConcat.segP1 GuardPartConcat.segP2
    GuardPartConcat.segE node_run no_body pstep1 snd fst cstk cloc cmem
    cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at
    arity results app map seq skipn firstn length Nat.leb upd_loc orb andb].

Lemma seg_h_eval : forall loc mem glo ev,
  exists t loc' v, evals uo bo O (plains_of GuardPartConcat.segH) (mkC loc [] mem glo ev)
                   = (t, ONext (mkC loc' [v] mem glo ev)).
Proof. intros. sg_norm. eexists. eexists. eexists. reflexivity. Qed.

Lemma seg_p1_eval : forall loc r mem glo ev,
  exists t loc' v, evals uo bo O (plains_of GuardPartConcat.segP1) (mkC loc [r] mem glo ev)
                   = (t, ONext (mkC loc' [v] mem glo ev)).
Proof. intros. sg_norm. eexists. eexists. eexists. reflexivity. Qed.

Lemma seg_p2_eval : forall loc mem glo ev,
  exists t loc' v, evals uo bo O (plains_of GuardPartConcat.segP2) (mkC loc [] mem glo ev)
                   = (t, ONext (mkC loc' [v] mem glo ev)).
Proof. intros. sg_norm. eexists. eexists. eexists. reflexivity. Qed.

Lemma seg_e_eval : forall loc mem glo ev,
  exists t s', evals uo bo O (plains_of GuardPartConcat.segE) (mkC loc [] mem glo ev) = (t, ONext s').
Proof. intros. sg_norm. eexists. eexists. reflexivity. Qed.

Theorem concat_halts : forall loc mem glo ev, ends (concat_tree c) (mkC loc [] mem glo ev).
Proof.
  intros loc mem glo ev.
  assert (H4 : forall l m g e, ends (plains_of GuardPartConcat.segE) (mkC l [] m g e)).
  { intros l m g e. destruct (seg_e_eval l m g e) as (t & s' & Ev).
    rewrite <- (app_nil_r (plains_of GuardPartConcat.segE)).
    exact (ends_free (plains_of GuardPartConcat.segE) [] _ t s' eq_refl Ev (ends_nil s')). }
  assert (H3 : forall l cc m g e,
            ends (GuardPartConcat.phase 140 3 :: plains_of GuardPartConcat.segE) (mkC l [cc] m g e)).
  { intros l cc m g e. apply phase_ends. intros l' m'. apply H4. }
  assert (H2 : forall l m g e,
            ends (plains_of GuardPartConcat.segP2 ++ GuardPartConcat.phase 140 3 :: plains_of GuardPartConcat.segE)
                 (mkC l [] m g e)).
  { intros l m g e. destruct (seg_p2_eval l m g e) as (t & l' & v & Ev).
    exact (ends_free (plains_of GuardPartConcat.segP2) _ _ t _ eq_refl Ev (H3 l' v m g e)). }
  assert (H1 : forall l cc m g e,
            ends (GuardPartConcat.phase 58 2 :: plains_of GuardPartConcat.segP2
                    ++ GuardPartConcat.phase 140 3 :: plains_of GuardPartConcat.segE) (mkC l [cc] m g e)).
  { intros l cc m g e. apply phase_ends. intros l' m'. apply H2. }
  assert (H0 : forall l r m g e,
            ends (plains_of GuardPartConcat.segP1 ++ GuardPartConcat.phase 58 2 :: plains_of GuardPartConcat.segP2
                    ++ GuardPartConcat.phase 140 3 :: plains_of GuardPartConcat.segE) (mkC l [r] m g e)).
  { intros l r m g e. destruct (seg_p1_eval l r m g e) as (t & l' & v & Ev).
    exact (ends_free (plains_of GuardPartConcat.segP1) _ _ t _ eq_refl Ev (H1 l' v m g e)). }
  destruct (seg_h_eval loc mem glo ev) as (t & l' & v & Ev).
  unfold concat_tree.
  exact (ends_free (plains_of GuardPartConcat.segH) _ _ t _ eq_refl Ev
           (ends_call 35%nat c _ l' v mem glo ev (H0 l' _ _ _ _))).
Qed.

(* Every event at the call's byte is the state the two lengths' reading
   leaves. *)
Lemma concat_call_only : forall f s tr o,
  run uo bo O f (concat_tree c) s = (tr, o) -> cstk s = [] ->
  forall y, In (35%nat, y) tr ->
    cstk y = [asked (cloc s) (cmem s)] /\ cmem y = cmem s /\ cglo y = cglo s /\ cev y = cev s.
Proof.
  intros f [loc stk mem glo ev] tr o E Hs y Hy. cbn [cstk] in Hs. subst stk. cbn [cloc cmem cglo cev].
  unfold concat_tree in E.
  destruct (run_seg uo bo O GuardPartConcat.segH _ f _ tr o E)
    as [[Hin _] | (sH & fH & t1 & t2 & Hp & _ & Hr & -> & Hin)].
  - exfalso. pose proof (Hin _ _ Hy) as H. cbn in H.
    repeat (destruct H as [H | H]; [discriminate H |]). exact H.
  - rewrite segH_steps in Hp. injection Hp as <-.
    apply in_app_or in Hy. destruct Hy as [Hy | Hy].
    + exfalso. pose proof (Hin _ _ Hy) as H. cbn in H.
      repeat (destruct H as [H | H]; [discriminate H |]). exact H.
    + destruct fH as [|fH]; [cbn [run] in Hr; injection Hr as <- _; destruct Hy |].
      cbn [run node_run cstk cloc cmem cglo cev length Nat.leb] in Hr.
      unfold results in Hr. cbn [seq map skipn app] in Hr.
      destruct (run uo bo O fH _ _) as [t3 o3] eqn:E3 in Hr. injection Hr as <- _.
      destruct Hy as [Hy | Hy].
      * injection Hy as <-. repeat split.
      * exfalso. pose proof (trace_poss uo bo O fH _ _ t3 o3 E3 _ _ Hy) as H. cbn in H.
        repeat (destruct H as [H | H]; [discriminate H |]). exact H.
Qed.

End Runs.

Print Assumptions phase_ends.
Print Assumptions concat_halts.
Print Assumptions concat_call_only.

(* ══ THE EXECUTION ═════════════════════════════════════════════════════ *)

Theorem concat_quiet_runs : forall uo bo (trees : Z -> option (list node)) (tbl : list Z) fm c ta loc mem glo ev r,
  trees fm = Some (concat_tree c) -> trees c = Some ta -> 0 <= c -> alloc_writes ta ->
  quiet_alloc uo bo ta mem glo (asked loc mem) r ->
  exists d Or fuel tr o s',
    exec_r uo bo trees tbl (S d) fm Or fuel (mkC loc [] mem glo ev) tr o /\ outst o s'
    /\ alloc_answer uo bo ta Or ev mem glo (asked loc mem) /\ oval Or ev 0%nat = r.
Proof.
  intros uo bo trees tbl fm c ta loc mem glo ev r Hf Hal Hc0 Haw
         (O1 & fa & s0 & tra & oa & sa & resta & Ra & Em0 & Eg0 & El0 & Tma & Outa & Sa).
  set (Or := mkO (fun _ : nat => cmem sa) (fun _ : nat => cglo sa) (fun (_ _ : nat) => r)).
  destruct (concat_halts uo bo Or c loc mem glo ev) as (f & tr & s' & Hrun).
  exists 1%nat, Or, f, tr, (ONext s'), s'.
  split; [| split; [reflexivity | split; [| reflexivity]]].
  2: { exists O1, fa, s0, tra, oa, sa.
       split; [exact Ra |]. split; [exact Em0 |]. split; [exact Eg0 |]. split; [exact El0 |].
       split; [rewrite <- Em0; exact (Haw uo bo O1 fa s0 tra oa Ra Tma sa Outa) |]. split; [exact Outa |].
       split; [reflexivity |]. split; [reflexivity |].
       exists resta. exact Sa. }
  cbn [exec_r]. exists (concat_tree c). split; [exact Hf |]. split; [exact Hrun |].
  intros q x np nr y' Hin Hy. rewrite concat_calls in Hin. cbn [In] in Hin.
  destruct Hin as [E | []]; injection E as <- <- <- <-.
  destruct (concat_call_only uo bo Or c f _ tr _ Hrun eq_refl y' Hy) as (Ys & Ym & Yg & Ye).
  cbn [cloc cmem cglo cev] in Ys, Ym, Yg, Ye.
  split; [rewrite Ys; cbn [length]; lia |].
  left. split; [exact Hc0 |].
  exists O1, fa, s0, tra, oa, sa.
  split; [| split; [| split; [exact Outa |]]].
  - destruct fa as [| fa']; [cbn [run] in Ra; injection Ra as _ <-; destruct Outa |].
    cbn [exec_r]. exists ta. split; [exact Hal |]. split; [exact Ra |].
    intros q0 x0 np0 nr0 y0 Hc0' Hy0. exfalso. exact (Tma q0 y0 Hy0 (calls_wild ta q0 x0 np0 nr0 Hc0')).
  - unfold entered. rewrite Ym, Yg, Ys.
    split; [exact Em0 | split; [exact Eg0 |]].
    intros i Hi. destruct i as [| i]; [exact El0 | lia].
  - unfold handed_back. cbn [omem oglo oval Or].
    split; [reflexivity | split; [reflexivity |]].
    intros _. exists resta. exact Sa.
Qed.

Print Assumptions concat_quiet_runs.

(* ══ OF A MODULE'S OWN FUNCTIONS ═══════════════════════════════════════ *)

Theorem concats_heap_runs : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  exists ta, tab (module_trees wasm) c = Some ta /\
  forall uo bo tbl loc mem glo ev r,
    quiet_alloc uo bo ta mem glo (asked loc mem) r ->
    exists d Or fuel tr o s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr o /\ outst o s'
      /\ alloc_answer uo bo ta Or ev mem glo (asked loc mem) /\ oval Or ev 0%nat = r.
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
  intros uo bo tbl loc mem glo ev r.
  exact (concat_quiet_runs uo bo (tab (module_trees wasm)) tbl f c ta loc mem glo ev r T1 Ta A0 Aw).
Qed.

Print Assumptions concats_heap_runs.

(* ... and the string that execution ends with. *)
Theorem concats_heap_made : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  exists ta, tab (module_trees wasm) c = Some ta /\
  forall uo bo tbl loc mem glo ev r0,
    let a := u32 (loc 0) in
    let b := u32 (loc 1) in
    let la := u32 (len_a loc mem) in
    let lb := u32 (len_b loc mem) in
    let r := u32 r0 in
    quiet_alloc uo bo ta mem glo (asked loc mem) r0 ->
    a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 -> 100 <= a -> 100 <= b ->
    (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r) ->
    (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r) ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r0]
      /\ (forall i, 0 <= i < la -> mbyte (cmem s') (r + 12 + i) = mbyte mem (a + 12 + i))
      /\ (forall i, 0 <= i < lb -> mbyte (cmem s') (r + 12 + la + i) = mbyte mem (b + 12 + i))
      /\ (forall y, ~ (r <= y < r + 12 + la + lb) -> ~ (48 <= y < 100) -> cmem s' y = mem y).
Proof.
  intros wasm fs f c H.
  destruct (concats_heap_runs wasm fs f c H) as (ta & Ta & Runs).
  destruct (concats_heap_joined wasm fs f c H) as (ta' & Ta' & Joined).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists ta. split; [exact Ta |].
  intros uo bo tbl loc mem glo ev r0 a b la lb r Hq Ha Hb Hr Ha100 Hb100 HapA HapB.
  destruct (Runs uo bo tbl loc mem glo ev r0 Hq) as (d & Or & fuel & tr & o & s' & He & Hs' & Hans & Ov).
  pose proof (Joined uo bo tbl d Or fuel (mkC loc [] mem glo ev) tr o He eq_refl) as R.
  cbv zeta in R. cbn [cloc cmem cglo cev] in R. rewrite Ov in R.
  specialize (R Hans Ha Hb Hr Ha100 Hb100 HapA HapB s' Hs').
  destruct R as (Sst & -> & R1 & R2 & R3).
  exists d, Or, fuel, tr, s'.
  split; [exact He |]. split; [exact Sst |]. split; [exact R1 |]. split; [exact R2 | exact R3].
Qed.

Print Assumptions concats_heap_made.

(* The allocator's run shown to be there. *)
Theorem concats_heap_bump : forall wasm fs f c,
  In (f, c, true) (concats_heap wasm fs) ->
  exists gl,
  forall uo bo tbl loc mem (glo : Z -> Z) ev msz,
    let a := u32 (loc 0) in
    let b := u32 (loc 1) in
    let la := u32 (len_a loc mem) in
    let lb := u32 (len_b loc mem) in
    let n := asked loc mem in
    let sz := al_sz n in
    let r0 := glo gl in
    let r := u32 r0 in
    al_over n = false -> al_classed uo sz = true -> al_head uo mem sz = 0 ->
    al_wrap uo r0 sz = false -> al_short uo msz r0 sz = false ->
    a + 12 + la < M32 -> b + 12 + lb < M32 -> r + 12 + la + lb < M32 -> 100 <= a -> 100 <= b ->
    (r + 12 + la + lb <= a + 12 \/ a + 12 + la <= r) ->
    (r + 12 + la + lb <= b + 12 \/ b + 12 + lb <= r) ->
    exists d Or fuel tr s',
      exec_r uo bo (tab (module_trees wasm)) tbl (S d) f Or fuel (mkC loc [] mem glo ev) tr (ONext s')
      /\ cstk s' = [r0]
      /\ (forall i, 0 <= i < la -> mbyte (cmem s') (r + 12 + i) = mbyte mem (a + 12 + i))
      /\ (forall i, 0 <= i < lb -> mbyte (cmem s') (r + 12 + la + i) = mbyte mem (b + 12 + i))
      /\ (forall y, ~ (r <= y < r + 12 + la + lb) -> ~ (48 <= y < 100) -> cmem s' y = mem y).
Proof.
  intros wasm fs f c H.
  destruct (concats_heap_made wasm fs f c H) as (ta & Ta & Made).
  assert (Ea : alloc_shape (module_trees wasm) c = true).
  { unfold concats_heap in H. apply in_map_iff in H. destruct H as ([f' c'] & E & _).
    cbn [fst snd] in E. injection E as -> -> E. apply andb_true_iff in E. exact (proj2 E). }
  destruct (bump_quiet wasm c Ea) as (ta' & gl & Ta' & Hq).
  rewrite Ta in Ta'. injection Ta' as <-.
  exists gl. intros uo bo tbl loc mem glo ev msz a b la lb n sz r0 r Hov Hcl Hh Hwr Hsh.
  exact (Made uo bo tbl loc mem glo ev r0 (Hq uo bo mem glo n msz Hov Hcl Hh Hwr Hsh)).
Qed.

Print Assumptions concats_heap_bump.
