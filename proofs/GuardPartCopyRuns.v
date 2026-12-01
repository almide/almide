(* Almide trust spine — the copying routine HAS a run, and it is the only one.

   GuardPartCopy.v says of the routine `copy_tree`: IF a run of it ends in a
   state, the destination's bytes are the source's. Here the routine is
   followed FORWARDS (GuardPartFuel.v) -- the pieces without a loop by
   `evals`, the rounds of the byte loop by induction on how many bytes are
   left -- so that the IF is discharged:

     copy_runs      from ANY stack, with the source range ending below the
                    top of the address space, the routine has a run that ends
                    at its end; the stack, the globals and the count of calls
                    are as they were, and the locals and the memory it ends
                    with do not depend on the stack it was entered with.
     copy_lands     with the two ranges in the address space and apart, the
                    memory that run ends with is `good`: the destination's
                    bytes are the source's as they were, every other byte as
                    it was.
     copy_ends_on   and EVERY run that did not stop for want of fuel is that
                    run (`run_one`): it ends at the routine's end, in such a
                    memory.

   The stack the routine is entered with is left free because a caller's
   call (GuardCalleeExec.v's `entered`) fixes the callee's arguments, memory
   and globals, not its stack.

   NOT SAID: that the addresses lie in the module's linear memory (the
   reference run has no bounds). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel.
Import ListNotations.
Open Scope Z_scope.

Section CopyRuns.
Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition small_pre : list node :=
  plains_of segA ++ NIf 22 false false (plains_of seg8) [] :: plains_of segB
    ++ [NIf 57 false false (plains_of seg4) []].

Lemma small_split : small = small_pre ++ [NBlock 84 false [NLoop 86 false loop_body]].
Proof. reflexivity. Qed.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 small_pre loop_body plains_of segH segA seg8 segB seg4 segL1 segL2 segE
    node_run no_body pstep1 snd fst cstk cloc cmem
    cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at
    arity results app map seq skipn firstn length Nat.leb upd_loc orb andb].

Lemma head_eval : forall loc st mem glo ev,
  exists t, evals uo bo O (plains_of segH) (mkC loc st mem glo ev)
            = (t, ONext (mkC loc ((if u32 (loc 2) <? u32 16 then 1 else 0) :: st) mem glo ev)).
Proof. intros. ev_norm. eexists. reflexivity. Qed.

Lemma big_eval : forall loc mem glo ev,
  exists t mem', evals uo bo O (plains_of segE) (mkC loc [] mem glo ev) = (t, ONext (mkC loc [] mem' glo ev)).
Proof. intros. ev_norm. eexists. eexists. reflexivity. Qed.

Lemma body_done : forall loc mem glo ev,
  (u32 (loc 1) <? u32 (loc 3)) = false ->
  exists t, evals uo bo O loop_body (mkC loc [] mem glo ev) = (t, OBr 1 (mkC loc [] mem glo ev)).
Proof.
  intros loc mem glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (u32 1) with 1. cbv beta iota.
  eexists. reflexivity.
Qed.

Lemma body_more : forall loc mem glo ev,
  (u32 (loc 1) <? u32 (loc 3)) = true ->
  exists t loc' mem', evals uo bo O loop_body (mkC loc [] mem glo ev) = (t, OBr 0 (mkC loc' [] mem' glo ev))
    /\ loc' 3 = loc 3 /\ loc' 1 = (u32 (loc 1) + u32 1) mod M32.
Proof.
  intros loc mem glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (u32 0) with 0. cbv beta iota.
  eexists. eexists. eexists. split; [reflexivity |]. split; reflexivity.
Qed.

Ltac mods := repeat match goal with
  | |- context [?a mod M32] => rewrite (Z.mod_small a M32) by (unfold M32 in *; lia)
  | H : context [?a mod M32] |- _ => rewrite (Z.mod_small a M32) in H by (unfold M32 in *; lia)
  end.

Lemma pre_eval : forall loc mem glo ev,
  u32 (loc 1) + u32 (loc 2) < M32 ->
  exists t loc' mem', evals uo bo O small_pre (mkC loc [] mem glo ev) = (t, ONext (mkC loc' [] mem' glo ev))
    /\ u32 (loc' 1) <= u32 (loc' 3).
Proof.
  intros loc mem glo ev Hr. ev_norm.
  match goal with |- context [is0 (if ?c then 0 else 1)] => destruct c eqn:E8 end;
  [change (is0 0) with true | change (is0 1) with false]; cbv beta iota;
  (match goal with |- context [is0 (if ?c then 0 else 1)] => destruct c eqn:E4 end;
   [change (is0 0) with true | change (is0 1) with false]; cbv beta iota;
   eexists; eexists; eexists; (split; [reflexivity |])).
  all: cbv beta iota.
  all: pose proof (Z.mod_pos_bound (loc 1) M32 ltac:(unfold M32; lia)) as B1;
       pose proof (Z.mod_pos_bound (loc 2) M32 ltac:(unfold M32; lia)) as B2;
       fold (u32 (loc 1)) in B1; fold (u32 (loc 2)) in B2;
       change (u32 8) with 8 in *; change (u32 4) with 4 in *;
       remember (u32 (loc 1)) as A eqn:HA; remember (u32 (loc 2)) as N eqn:HN; clear HA HN;
       unfold u32 in *;
       repeat match goal with
         | H : (_ <? _) = false |- _ => apply Z.ltb_ge in H
         | H : (_ <? _) = true |- _ => apply Z.ltb_lt in H
         end;
       mods; lia.
Qed.

(* ── the loop that copies byte by byte, followed forwards ── *)

Section Loop.
Variable glo0 : Z -> Z.
Variable ev0 : nat.

(* `k` bytes are left: the source address is `k` below the end pointer. *)
Definition linv (k : nat) (s : cst) : Prop :=
  exists loc mem, s = mkC loc [] mem glo0 ev0 /\ u32 (loc 3) = u32 (loc 1) + Z.of_nat k.

Definition lout (o : outcome) : Prop := exists loc mem, o = OBr 0 (mkC loc [] mem glo0 ev0).

Lemma loop_runs : forall k s, linv k s ->
  exists f tr o, run uo bo O f [NLoop 86 false loop_body] s = (tr, o) /\ lout o /\ o <> OFuel.
Proof.
  apply (loop_forward uo bo O 86%nat false loop_body linv lout eq_refl).
  - intros s (loc & mem & -> & H). cbn [with_stk cstk].
    destruct (body_done loc mem glo0 ev0) as (t & Eb).
    { apply Z.ltb_ge. lia. }
    exists t, (OBr 1 (mkC loc [] mem glo0 ev0)). split; [exact Eb |]. split; [intros s1; discriminate |].
    split; [discriminate |]. exists loc, mem. reflexivity.
  - intros k s (loc & mem & -> & H). cbn [with_stk cstk].
    pose proof (Z.mod_pos_bound (loc 3) M32 ltac:(unfold M32; lia)) as B3. fold (u32 (loc 3)) in B3.
    pose proof (Z.mod_pos_bound (loc 1) M32 ltac:(unfold M32; lia)) as B1. fold (u32 (loc 1)) in B1.
    destruct (body_more loc mem glo0 ev0) as (t & loc' & mem' & Eb & M3 & M1).
    { apply Z.ltb_lt. lia. }
    exists t, (mkC loc' [] mem' glo0 ev0). split; [exact Eb |].
    exists loc', mem'. split; [reflexivity |].
    rewrite M3, M1, H. change (u32 1) with 1.
    assert (E : u32 ((u32 (loc 1) + 1) mod M32) = u32 (loc 1) + 1).
    { unfold u32 at 1. rewrite Z.mod_mod by (unfold M32; lia). apply Z.mod_small. lia. }
    rewrite E. lia.
Qed.

End Loop.

(* ── the whole routine ── *)

(* The arm the routine takes, from an empty stack: it has a run that ends at
   its end, with an empty stack, the globals and the count of calls as they
   were. *)
Lemma arm_runs : forall loc mem glo ev c,
  u32 (loc 1) + u32 (loc 2) < M32 ->
  exists f t loc' mem',
    run uo bo O f (if u32 c =? 0 then plains_of segE else small) (mkC loc [] mem glo ev)
    = (t, ONext (mkC loc' [] mem' glo ev)).
Proof.
  intros loc mem glo ev c Hr. destruct (u32 c =? 0).
  - destruct (big_eval loc mem glo ev) as (t & mem' & Ev).
    exists (S (wts (plains_of segE))), t, loc, mem'.
    rewrite (evals_run uo bo O (S (wts (plains_of segE))) (plains_of segE) _ eq_refl (Nat.lt_succ_diag_r _)).
    exact Ev.
  - destruct (pre_eval loc mem glo ev Hr) as (t1 & loc1 & mem1 & Epre & Hle).
    assert (Hinv : linv glo ev (Z.to_nat (u32 (loc1 3) - u32 (loc1 1))) (mkC loc1 [] mem1 glo ev)).
    { exists loc1, mem1. split; [reflexivity | lia]. }
    destruct (loop_runs glo ev _ _ Hinv) as (fL & tL & oL & EL & (loc2 & mem2 & ->) & HoL).
    assert (Hrest : forall s1, leave false (cstk (mkC loc1 [] mem1 glo ev)) (OBr 0 (mkC loc2 [] mem2 glo ev)) = ONext s1 ->
              exists f' t2 o2, run uo bo O f' [] s1 = (t2, o2) /\ o2 <> OFuel).
    { intros s1 _. exists 1%nat, [], (ONext s1). split; [reflexivity | discriminate]. }
    destruct (run_block_then uo bo O 84%nat false [NLoop 86 false loop_body] []
                (mkC loc1 [] mem1 glo ev) fL tL _ EL HoL Hrest)
      as (FB & trB & o' & EB & Ho' & Hm).
    cbn in Hm. destruct Hm as (f' & t2 & Er).
    destruct f' as [|f']; [cbn [run] in Er; injection Er as _ <-; exfalso; exact (Ho' eq_refl) |].
    cbn [run] in Er. injection Er as _ <-.
    destruct (run_free_then uo bo O small_pre [NBlock 84 false [NLoop 86 false loop_body]]
                (mkC loc [] mem glo ev) t1 (mkC loc1 [] mem1 glo ev) FB trB _ eq_refl Epre EB Ho')
      as (F & tr & E).
    exists F, tr, loc2, mem2. rewrite small_split. exact E.
Qed.

(* From ANY stack, with the source range ending below the top of the address
   space: the routine has a run that ends at its end, the stack, the globals
   and the count of calls as they were -- and the locals and the memory it
   ends with do not depend on the stack it was entered with. *)
Theorem copy_runs : forall loc mem glo ev,
  u32 (loc 1) + u32 (loc 2) < M32 ->
  exists loc' mem', forall st,
    exists F tr, run uo bo O F copy_tree (mkC loc st mem glo ev) = (tr, ONext (mkC loc' st mem' glo ev)).
Proof.
  intros loc mem glo ev Hr.
  destruct (arm_runs loc mem glo ev (if u32 (loc 2) <? u32 16 then 1 else 0) Hr) as (fa & ta & loc' & mem' & Ea).
  exists loc', mem'. intros st.
  destruct (head_eval loc st mem glo ev) as (tH & EH).
  assert (Hrest : forall s1, leave false st (ONext (mkC loc' [] mem' glo ev)) = ONext s1 ->
            exists f' t2 o2, run uo bo O f' [] s1 = (t2, o2) /\ o2 <> OFuel).
  { intros s1 _. exists 1%nat, [], (ONext s1). split; [reflexivity | discriminate]. }
  destruct (run_if_then uo bo O 5%nat false true small (plains_of segE) [] loc _ st mem glo ev fa ta _
              Ea ltac:(discriminate) Hrest) as (FI & trI & o' & EI & Ho' & Hm).
  cbn in Hm. destruct Hm as (f' & t2 & Er).
  destruct f' as [|f']; [cbn [run] in Er; injection Er as _ <-; exfalso; exact (Ho' eq_refl) |].
  cbn [run] in Er. injection Er as _ <-.
  destruct (run_free_then uo bo O (plains_of segH) [NIf 5 false true small (plains_of segE)]
              (mkC loc st mem glo ev) tH _ FI trI _ eq_refl EH EI Ho') as (F & tr & E).
  exists F, tr. exact E.
Qed.

(* With the two ranges in the address space and apart: the memory is `good`. *)
Theorem copy_lands : forall loc mem glo ev,
  u32 (loc 0) + u32 (loc 2) <= M32 -> u32 (loc 1) + u32 (loc 2) < M32 ->
  (u32 (loc 0) + u32 (loc 2) <= u32 (loc 1) \/ u32 (loc 1) + u32 (loc 2) <= u32 (loc 0)) ->
  exists loc' mem',
    good mem (u32 (loc 0)) (u32 (loc 1)) (u32 (loc 2)) mem'
    /\ forall st, exists F tr,
         run uo bo O F copy_tree (mkC loc st mem glo ev) = (tr, ONext (mkC loc' st mem' glo ev)).
Proof.
  intros loc mem glo ev Hd Hs Hap.
  destruct (copy_runs loc mem glo ev Hs) as (loc' & mem' & Hall).
  exists loc', mem'. split; [| exact Hall].
  destruct (Hall []) as (F & tr & E).
  pose proof (Z.mod_pos_bound (loc 0) M32 ltac:(unfold M32; lia)) as B0.
  pose proof (Z.mod_pos_bound (loc 1) M32 ltac:(unfold M32; lia)) as B1.
  pose proof (Z.mod_pos_bound (loc 2) M32 ltac:(unfold M32; lia)) as B2.
  fold (u32 (loc 0)) in B0. fold (u32 (loc 1)) in B1. fold (u32 (loc 2)) in B2.
  exact (copy_ends uo bo O mem (u32 (loc 0)) (u32 (loc 1)) (u32 (loc 2)) ltac:(lia) Hap
           F (mkC loc [] mem glo ev) tr _ E eq_refl eq_refl eq_refl eq_refl eq_refl
           (mkC loc' [] mem' glo ev) eq_refl).
Qed.

(* Every run that did not stop for want of fuel is that one. *)
Theorem copy_ends_on : forall f s tr o,
  run uo bo O f copy_tree s = (tr, o) -> o <> OFuel ->
  u32 (cloc s 0) + u32 (cloc s 2) <= M32 -> u32 (cloc s 1) + u32 (cloc s 2) < M32 ->
  (u32 (cloc s 0) + u32 (cloc s 2) <= u32 (cloc s 1) \/ u32 (cloc s 1) + u32 (cloc s 2) <= u32 (cloc s 0)) ->
  exists s', o = ONext s' /\ cstk s' = cstk s /\ cglo s' = cglo s /\ cev s' = cev s
    /\ good (cmem s) (u32 (cloc s 0)) (u32 (cloc s 1)) (u32 (cloc s 2)) (cmem s').
Proof.
  intros f [loc st mem glo ev] tr o E Ho Hd Hs Hap. cbn [cloc cmem cstk cglo cev] in *.
  destruct (copy_lands loc mem glo ev Hd Hs Hap) as (loc' & mem' & Hg & Hall).
  destruct (Hall st) as (F & tr' & E').
  destruct (run_one uo bo O f F copy_tree _ tr o tr' _ E Ho E' ltac:(discriminate)) as (_ & ->).
  exists (mkC loc' st mem' glo ev).
  split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity | exact Hg].
Qed.

End CopyRuns.

Print Assumptions copy_runs.
Print Assumptions copy_lands.
Print Assumptions copy_ends_on.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Of a function of the module that IS the routine (`module_copies`): from
   any state whose first three locals name two ranges that lie in the address
   space (the source's ending below its top) and do not overlap, its tree has
   a run that ends at its end with the destination's bytes the source's as
   they were and every other byte as it was -- the stack, the globals and the
   count of calls untouched -- and every run that did not stop for want of
   fuel ends so. *)
Theorem module_copy_runs : forall wasm f,
  module_copies wasm f ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O s,
    u32 (cloc s 0) + u32 (cloc s 2) <= M32 ->
    u32 (cloc s 1) + u32 (cloc s 2) < M32 ->
    (u32 (cloc s 0) + u32 (cloc s 2) <= u32 (cloc s 1) \/ u32 (cloc s 1) + u32 (cloc s 2) <= u32 (cloc s 0)) ->
    (exists F tr s', run uo bo O F tree s = (tr, ONext s'))
    /\ forall fuel tr o, run uo bo O fuel tree s = (tr, o) -> o <> OFuel ->
         exists s', o = ONext s' /\ cstk s' = cstk s /\ cglo s' = cglo s /\ cev s' = cev s
           /\ good (cmem s) (u32 (cloc s 0)) (u32 (cloc s 1)) (u32 (cloc s 2)) (cmem s').
Proof.
  intros wasm f Ht tree Ht' uo bo O s Hd Hs Hap.
  unfold module_copies in Ht. rewrite Ht in Ht'. injection Ht' as <-. split.
  - destruct s as [loc st mem glo ev]. cbn [cloc] in Hs.
    destruct (copy_runs uo bo O loc mem glo ev Hs) as (loc' & mem' & Hall).
    destruct (Hall st) as (F & tr & E). exists F, tr, (mkC loc' st mem' glo ev). exact E.
  - intros fuel tr o E Ho. exact (copy_ends_on uo bo O fuel s tr o E Ho Hd Hs Hap).
Qed.

Print Assumptions module_copy_runs.
