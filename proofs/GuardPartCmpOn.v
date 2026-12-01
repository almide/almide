(* Almide trust spine — the routine that orders two strings, entered on ANY
   stack, and a call of it followed.

   GuardPartCmp.v's `cmp_runs` and `cmp_ends` are of runs from an empty
   stack. A call that is followed (GuardCalleeExec.v's `exec_r`) enters its
   callee on a stack nothing is said of, so to say what a FOLLOWED call of
   the routine answers the theorems are wanted of every stack.

   The reference run enters a block, a loop and the arms of an `if` on an
   empty stack and puts the stack back when they are left, so the rounds of
   the loop (GuardPartCmp.v's `loop_runs`) are as they were; only the pieces
   before and after it see the stack the routine was entered on.

     cmp_runs_on   from any stack the routine HAS a run that ends in a state:
                   at its end with `cmp_val` on top of the stack it was
                   entered on, or in a return with `cmp_val` alone -- memory,
                   globals and the count of calls as they were.
     cmp_ends_on   every run that did not stop for want of fuel is that run.
     call_cmp      a call, in an execution that follows its calls, of a
                   function whose tree is the routine's, with the two strings
                   on top of the stack: the call leaves memory and globals as
                   it was come to, and what it answers is `cmp_val` of the
                   memory it was come to and those two strings.

   NOT SAID: that the arguments are strings. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal
  GuardPartFuel GuardPartCmp.
Import ListNotations.
Open Scope Z_scope.

Section CmpOn.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Ltac ev_norm :=
  cbv beta iota zeta delta [evals eval1 cmp_pre cmp_body cmp_post_l node_run no_body pstep1 snd fst cstk cloc cmem
    cglo cev with_stk bsem GuardPath.bsem usem GuardPath.usem bop_of uop_of width mload Z.eqb Pos.eqb leave leave_at
    arity results app map seq skipn firstn length Nat.leb upd_loc orb andb
    slen sbyte shorter sgn add32 sub32 mul32 shl32].

(* The part before the loop, on any stack. *)
Lemma pre_eval_on : forall loc st m glo ev,
  exists t, evals uo bo O cmp_pre (mkC loc st m glo ev) = (t, ONext (mkC (pre_loc loc m) st m glo ev)).
Proof. intros loc st m glo ev. unfold pre_loc. ev_norm. eexists. reflexivity. Qed.

(* The part after the loop, on any stack: the return is from inside an `if`,
   whose arm the reference run enters on an empty stack. *)
Lemma post_eq_on : forall loc st m glo ev,
  (u32 (loc 4) =? u32 (loc 5)) = true ->
  exists t, evals uo bo O cmp_post_l (mkC loc st m glo ev) = (t, ORet (mkC loc [0] m glo ev)).
Proof.
  intros loc st m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 1) with false. cbv beta iota.
  eexists. reflexivity.
Qed.

Lemma post_ne_on : forall loc st m glo ev,
  (u32 (loc 4) =? u32 (loc 5)) = false ->
  exists t, evals uo bo O cmp_post_l (mkC loc st m glo ev)
            = (t, ONext (mkC loc (sgn (loc 4) (loc 5) :: st) m glo ev)).
Proof.
  intros loc st m glo ev. ev_norm. intros H. rewrite H. cbv beta iota. change (is0 0) with true. cbv beta iota.
  eexists. reflexivity.
Qed.

(* How a run ends: at the routine's end with the value on top of the stack it
   was entered on, or in a return with the value alone; nothing else changed. *)
Definition cmp_out_on (m : Z -> Z) (a b : Z) (glo : Z -> Z) (ev : nat) (st : list Z) (o : outcome) : Prop :=
  exists s', ((o = ONext s' /\ cstk s' = cmp_val m a b :: st) \/ (o = ORet s' /\ cstk s' = [cmp_val m a b]))
    /\ cmem s' = m /\ cglo s' = glo /\ cev s' = ev.

Theorem cmp_runs_on : forall loc st m glo ev,
  exists F tr o, run uo bo O F cmp_tree (mkC loc st m glo ev) = (tr, o)
                 /\ cmp_out_on m (loc 0) (loc 1) glo ev st o.
Proof.
  intros loc st m glo ev.
  destruct (pre_eval_on loc st m glo ev) as (t1 & Epre).
  assert (Hinv : inv m (loc 0) (loc 1) glo ev (cmp_d m (loc 0) (loc 1)) (mkC (pre_loc loc m) [] m glo ev)).
  { exists (pre_loc loc m). split; [reflexivity |]. rewrite Nat.sub_diag.
    split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |].
    split; [reflexivity |]. split; [reflexivity | apply Nat.le_refl]. }
  destruct (loop_runs uo bo O m (loc 0) (loc 1) glo ev _ Hinv) as (fL & tL & oL & EL & HW & HoL).
  assert (Hpost : forall s2, leave false (cstk (mkC (pre_loc loc m) st m glo ev)) oL = ONext s2 ->
            exists f' t2 o2, run uo bo O f' cmp_post_l s2 = (t2, o2) /\ o2 <> OFuel).
  { intros s2 Hl. destruct HW as [(_ & loc2 & -> & _) | (_ & loc2 & ->)]; [| discriminate Hl].
    cbn in Hl. injection Hl as <-.
    destruct (u32 (loc2 4) =? u32 (loc2 5)) eqn:E.
    - destruct (post_eq_on loc2 st m glo ev E) as (t & Ev).
      exists (S (wts cmp_post_l)), t. eexists.
      split; [rewrite (evals_run uo bo O (S (wts cmp_post_l)) cmp_post_l _ eq_refl (Nat.lt_succ_diag_r _)); exact Ev | discriminate].
    - destruct (post_ne_on loc2 st m glo ev E) as (t & Ev).
      exists (S (wts cmp_post_l)), t. eexists.
      split; [rewrite (evals_run uo bo O (S (wts cmp_post_l)) cmp_post_l _ eq_refl (Nat.lt_succ_diag_r _)); exact Ev | discriminate]. }
  destruct (run_block_then uo bo O 30%nat false [NLoop 32 false cmp_body] cmp_post_l
              (mkC (pre_loc loc m) st m glo ev) fL tL oL EL HoL Hpost)
    as (FB & trB & o' & EB & Ho' & Hm).
  destruct (run_free_then uo bo O cmp_pre (NBlock 30 false [NLoop 32 false cmp_body] :: cmp_post_l)
              (mkC loc st m glo ev) t1 (mkC (pre_loc loc m) st m glo ev) FB trB o' eq_refl Epre EB Ho')
    as (F & tr & E).
  exists F, tr, o'. split; [exact E |].
  unfold cmp_out_on, cmp_val.
  destruct HW as [(Hd & loc2 & -> & M4 & M5) | (Hd & loc2 & ->)].
  - cbn in Hm. destruct Hm as (f' & t2 & Er).
    pose proof (run_evals uo bo O f' cmp_post_l _ t2 o' eq_refl Er Ho') as Ev.
    rewrite Hd, Nat.ltb_irrefl. rewrite <- M4, <- M5.
    destruct (u32 (loc2 4) =? u32 (loc2 5)) eqn:Q.
    + destruct (post_eq_on loc2 st m glo ev Q) as (t & Ev').
      assert (Eq : (t, ORet (mkC loc2 [0] m glo ev)) = (t2, o')) by (rewrite <- Ev'; exact Ev).
      injection Eq as _ <-.
      eexists. split; [right; split; reflexivity |]. repeat split.
    + destruct (post_ne_on loc2 st m glo ev Q) as (t & Ev').
      assert (Eq : (t, ONext (mkC loc2 (sgn (loc2 4) (loc2 5) :: st) m glo ev)) = (t2, o'))
        by (rewrite <- Ev'; exact Ev).
      injection Eq as _ <-.
      eexists. split; [left; split; reflexivity |]. repeat split.
  - cbn in Hm. subst o'. apply Nat.ltb_lt in Hd. rewrite Hd.
    eexists. split; [right; split; reflexivity |]. repeat split.
Qed.

(* Every run that did not stop for want of fuel is that one. *)
Theorem cmp_ends_on : forall f s tr o,
  run uo bo O f cmp_tree s = (tr, o) -> o <> OFuel ->
  cmp_out_on (cmem s) (cloc s 0) (cloc s 1) (cglo s) (cev s) (cstk s) o.
Proof.
  intros f [loc stk m glo ev] tr o E Ho. cbn [cmem cloc cglo cev cstk].
  destruct (cmp_runs_on loc stk m glo ev) as (F & tr' & o' & E' & Hout).
  assert (Ho' : o' <> OFuel).
  { destruct Hout as (s' & [[-> _] | [-> _]] & _); discriminate. }
  destruct (run_one uo bo O f F cmp_tree _ tr o tr' o' E Ho E' Ho') as (_ & ->). exact Hout.
Qed.

End CmpOn.

Print Assumptions cmp_runs_on.
Print Assumptions cmp_ends_on.

(* ── a call of it, followed ── *)

Section Called.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* A call of a function whose tree is the routine's, in an execution that
   follows its calls, on the stack `b :: a :: _`: memory and globals as the
   call was come to, and the answer `cmp_val` of that memory and the two. *)
Theorem call_cmp : forall d Or c y a b rest,
  trees c = Some cmp_tree -> 0 <= c ->
  cstk y = b :: a :: rest ->
  ((2 <= length (cstk y))%nat
   /\ ((0 <= c
        /\ exists O' fuel' s' tr' o' sf,
             exec_r uo bo trees tbl d c O' fuel' s' tr' o'
             /\ entered 2 y s' /\ outst o' sf /\ handed_back Or 1 y sf)
       \/ (c < 0
           /\ exists t0 O' fuel' s' tr' o' sf,
                In t0 tbl /\ exec_r uo bo trees tbl d t0 O' fuel' s' tr' o'
                /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
       \/ (0 <= c /\ trees c = None /\ oglo Or (cev y) = cglo y))) ->
  omem Or (cev y) = cmem y
  /\ oglo Or (cev y) = cglo y
  /\ oval Or (cev y) 0%nat = cmp_val (cmem y) a b.
Proof.
  intros d Or c y a b rest Hc Hc0 Hy [_ [H | [H | H]]].
  - destruct H as (_ & O' & fuel' & s' & tr' & o' & sf & He & (Em & Eg & El) & Hsf & (Bm & Bg & Bv)).
    destruct d as [|d]; [destruct He |].
    cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & _). rewrite Hc in Ht. injection Ht as <-.
    assert (Ho : o' <> OFuel) by (intros ->; exact Hsf).
    pose proof (cmp_ends_on uo bo O' fuel' s' tr' o' Hrun Ho) as (s1 & Hs1 & Rm & Rg & _).
    pose proof (El 0%nat ltac:(lia)) as L0. pose proof (El 1%nat ltac:(lia)) as L1.
    rewrite Hy in L0, L1. cbn [nth Nat.sub] in L0, L1.
    change (Z.of_nat 0) with 0 in L0. change (Z.of_nat 1) with 1 in L1.
    rewrite L0, L1, Em in Hs1. rewrite Em in Rm. rewrite Eg in Rg.
    destruct (Bv eq_refl) as (rest' & Bs).
    assert (Esf : s1 = sf) by (destruct Hs1 as [[-> _] | [-> _]]; exact Hsf).
    subst s1. rewrite Bm, Bg. split; [exact Rm |]. split; [exact Rg |].
    destruct Hs1 as [[_ Hst] | [_ Hst]]; rewrite Bs in Hst; injection Hst as Hv _; exact Hv.
  - destruct H as (Hneg & _). lia.
  - destruct H as (_ & Hn & _). rewrite Hc in Hn. discriminate Hn.
Qed.

End Called.

Print Assumptions call_cmp.
