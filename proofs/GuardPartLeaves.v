(* Almide trust spine — WHAT A FUNCTION DOES TO MEMORY AND THE GLOBALS IS WHAT
   ITS OWN WRITING INSTRUCTIONS AND ITS CALLS DO, ONE AFTER ANOTHER.

   GuardPartHeapWorld.v's chain speaks of steps: a call of a routine, or code
   that leaves memory so and so. A module's function is neither: it is a tree
   of instructions, some of which write and some of which call. This file
   says how the two meet, of the module's own execution (GuardPartModExec.v's
   `mfun`) and of ANY relation between two states of memory and the globals
   that holds of a state and itself and goes on from step to step (`R`):

     leaf_runs        if `R` holds across every instruction of the tree that
                      writes (a store, `memory.copy`, `memory.fill`,
                      `global.set`: from the state it is come to with, to the
                      state it leaves), across every call (from the state the
                      call is come to with, to the memory and the globals the
                      call hands back) and across `memory.grow` (to the
                      memory the environment answers), then `R` holds from
                      the state the tree is entered with to the state it
                      ends in. Every other instruction leaves memory and the
                      globals as they were.
     mfun_leaves      the same of a module's function: where `R` holds across
                      its writing instructions, across EVERY EXECUTION THAT
                      ENDS of each function it calls by index, of each
                      function of the table when it calls through the table,
                      and across what the host answers when it calls a
                      function without a tree, `R` holds across every
                      execution of it that ends.
     writes_none, mfun_writes_none
                      a function with NO WRITING INSTRUCTION OF ITS OWN and no
                      `memory.grow` (`writes_none`, the kernel's check of its
                      tree): the first of those premises is gone -- what it
                      does is what its calls do.
     tro, tro_keeps   THE FUNCTIONS THAT ONLY READ, THROUGH THEIR CALLS TOO:
                      the least list that holds a function with no writing
                      instruction of its own (`writes_none`) whose every call
                      is by index, of a function with a tree, and of a
                      function already in the list (`tro`, computed by the
                      kernel in as many rounds as it is told). Every
                      execution of such a function that ends leaves memory
                      and every global as it was entered with.
     calls_tro        so a call of one, from whatever state a chain has come
                      to, is a step of GuardPartHeapWorld.v's chain that
                      changes nothing. GuardPartReadOnly.v's functions (no
                      call at all) are the first round.

   Beside GuardPartRunInv.v: `run_keeps` there is the same of the REFERENCE
   run of one tree (a call answered by a table of answers) and of a property
   of one state, its premise asked AT THE EVENTS the run comes to; here the
   run is the module's own -- a call is the execution of the function called
   -- the statement is of two states, and the premise is asked of an
   instruction in EVERY state (so it can be met only by an instruction that
   is a step wherever it stands: GuardPartLeafSteps.v's `global.set`. A store
   is a step only where a rule says where it writes: that needs the premise
   at the events, which is not here).

   NOT SAID: that any writing instruction of a module IS a step of the chain
   (`mfun_leaves` hands the question on, one instruction at a time: it is the
   premise); that a function ENDS; anything of the locals or of what a
   function answers; of a function that calls through the table or calls an
   import, that it is in `tro` (it is not: the check asks every call by index,
   of a tree); that the memory read is in bounds (the reference run's memory
   is every address). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartHeapWorld
  GuardPartReadOnly.
Import ListNotations.
Open Scope Z_scope.

(* Memory and the globals. *)
Definition mg : Type := ((Z -> Z) * (Z -> Z))%type.
Definition mg_of (s : cst) : mg := (cmem s, cglo s).

(* An instruction that writes neither memory nor a global. *)
Definition qplain (i : plain) : bool :=
  match i with
  | QGSet _ | QStore _ _ | QCopy | QFill => false
  | _ => true
  end.

(* The writing instructions a tree holds. *)
Fixpoint writes1 (n : node) : list plain :=
  match n with
  | NPlain _ i => if qplain i then [] else [i]
  | NBlock _ _ body => flat_map writes1 body
  | NLoop _ _ body => flat_map writes1 body
  | NIf _ _ _ thn els => flat_map writes1 thn ++ flat_map writes1 els
  | _ => []
  end.

Definition writes (ns : list node) : list plain := flat_map writes1 ns.

(* Whether it holds an instruction of the environment's that may write memory
   (`memory.grow`). *)
Fixpoint may_grow1 (n : node) : bool :=
  match n with
  | NBlock _ _ body => existsb may_grow1 body
  | NLoop _ _ body => existsb may_grow1 body
  | NIf _ _ _ thn els => existsb may_grow1 thn || existsb may_grow1 els
  | NOther _ _ _ wm => wm
  | _ => false
  end.

Definition may_grow (ns : list node) : bool := existsb may_grow1 ns.

Lemma plain_keeps : forall uo bo i s s',
  qplain i = true -> pstep1 uo bo i s = Some s' -> mg_of s' = mg_of s.
Proof.
  intros uo bo i s s' Hq Hp.
  pose proof (pstep1_framed uo bo i s s' ([], false, false) Hp) as F.
  destruct i; cbn [qplain] in Hq; try discriminate Hq; cbn [wplain framed] in F;
    destruct F as (_ & Fm & Fg); unfold mg_of; rewrite (Fm eq_refl), (Fg eq_refl); reflexivity.
Qed.

(* ══ A TREE ═════════════════════════════════════════════════════════════ *)

Section Leaf.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable E : orc.
Variable H : node -> cst -> option ans.

Variable R : mg -> mg -> Prop.
Hypothesis Rrefl : forall a, R a a.
Hypothesis Rtrans : forall a b c, R a b -> R b c -> R a c.

(* The calls, the writing instructions and the growing of memory `R` is
   known across. *)
Variable Pc : Z -> Prop.
Variable Pw : plain -> Prop.
Variable Pg : Prop.
Hypothesis HC : forall pos x np nr y a, Pc x -> H (NCall pos x np nr) y = Some a ->
  R (mg_of y) (fst (fst a), snd (fst a)).
Hypothesis HW : forall i s s', Pw i -> pstep1 uo bo i s = Some s' -> R (mg_of s) (mg_of s').
Hypothesis HG : Pg -> forall y, R (mg_of y) (omem E (cev y), cglo y).

Definition ok1 (n : node) : Prop :=
  (forall q x np nr, In (q, x, np, nr) (calls1 n) -> Pc x)
  /\ (forall i, In i (writes1 n) -> Pw i)
  /\ (may_grow1 n = true -> Pg).

Definition ok (ns : list node) : Prop :=
  (forall q x np nr, In (q, x, np, nr) (calls ns) -> Pc x)
  /\ (forall i, In i (writes ns) -> Pw i)
  /\ (may_grow ns = true -> Pg).

Lemma ok_cons : forall n r, ok (n :: r) -> ok1 n /\ ok r.
Proof.
  intros n r (A & B & C). unfold calls, writes, may_grow in A, B, C. cbn [flat_map existsb] in A, B, C.
  split.
  - split; [| split].
    + intros q x np nr Hin. apply (A q x np nr). apply in_or_app. left. exact Hin.
    + intros i Hin. apply B. apply in_or_app. left. exact Hin.
    + intros Hg. apply C. rewrite Hg. reflexivity.
  - split; [| split].
    + intros q x np nr Hin. apply (A q x np nr). apply in_or_app. right. exact Hin.
    + intros i Hin. apply B. apply in_or_app. right. exact Hin.
    + intros Hg. apply C. unfold may_grow in Hg. rewrite Hg. apply orb_true_r.
Qed.

Lemma ok_one : forall n, ok1 n -> ok [n].
Proof.
  intros n (A & B & C). split; [| split].
  - intros q x np nr Hin. unfold calls in Hin. cbn [flat_map] in Hin. rewrite app_nil_r in Hin. exact (A q x np nr Hin).
  - intros i Hin. unfold writes in Hin. cbn [flat_map] in Hin. rewrite app_nil_r in Hin. exact (B i Hin).
  - intros Hg. unfold may_grow in Hg. cbn [existsb] in Hg. rewrite orb_false_r in Hg. exact (C Hg).
Qed.

Lemma ok_if : forall pos res he thn els, ok1 (NIf pos res he thn els) -> ok thn /\ ok els.
Proof.
  intros pos res he thn els (A & B & C). cbn [calls1 writes1 may_grow1] in *.
  split.
  - split; [| split].
    + intros q x np nr Hin. apply (A q x np nr). apply in_or_app. left. exact Hin.
    + intros i Hin. apply B. apply in_or_app. left. exact Hin.
    + intros Hg. apply C. unfold may_grow in Hg. rewrite Hg. reflexivity.
  - split; [| split].
    + intros q x np nr Hin. apply (A q x np nr). apply in_or_app. right. exact Hin.
    + intros i Hin. apply B. apply in_or_app. right. exact Hin.
    + intros Hg. apply C. unfold may_grow in Hg. rewrite Hg. apply orb_true_r.
Qed.

Definition leaf_list (f : nat) : Prop :=
  forall ns s t o, mrun uo bo E H f ns s = (t, o) -> ok ns ->
  forall s', outst o s' -> R (mg_of s) (mg_of s').

Definition leaf_node (f : nat) : Prop :=
  forall n s t1 o1, mnode uo bo E H (mrun uo bo E H f) n s = (t1, o1) -> ok1 n ->
  forall s1, outst o1 s1 -> R (mg_of s) (mg_of s1).

Lemma same_mg : forall s s', cmem s' = cmem s -> cglo s' = cglo s -> R (mg_of s) (mg_of s').
Proof. intros s s' Em Eg. unfold mg_of. rewrite Em, Eg. apply Rrefl. Qed.

Lemma leaf_node_step : forall f, leaf_list f -> leaf_node f.
Proof.
  intros f P n s t1 o1 E1 Hok s1 Ho.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [mnode node_run] in E1.
  - (* an instruction that is no control *)
    injection E1 as _ <-.
    destruct (pstep1 uo bo i s) as [s2|] eqn:Ei; cbn [outst] in Ho; [| contradiction]. subst s2.
    destruct (qplain i) eqn:Eq.
    + rewrite (plain_keeps uo bo i s s1 Eq Ei). apply Rrefl.
    + destruct Hok as (_ & B & _). cbn [writes1] in B. rewrite Eq in B.
      exact (HW i s s1 (B i (or_introl eq_refl)) Ei).
  - (* block *)
    destruct (mrun uo bo E H f body (with_stk s [])) as [t ob] eqn:Eb. injection E1 as _ <-.
    destruct (leave_outst res (cstk s) ob s1 Ho) as (sb & Hsb & _ & Em & Eg).
    apply (Rtrans _ (mg_of sb)); [| exact (same_mg sb s1 Em Eg)].
    exact (P body _ t ob Eb Hok sb Hsb).
  - (* loop *)
    destruct (mrun uo bo E H f body (with_stk s [])) as [t ob] eqn:Eb.
    assert (Hbody : forall sb, outst ob sb -> R (mg_of s) (mg_of sb)).
    { intros sb Hsb. exact (P body _ t ob Eb Hok sb Hsb). }
    assert (Hleave : forall t', ((pos, s) :: t, leave res (cstk s) ob) = (t', o1) -> R (mg_of s) (mg_of s1)).
    { intros t' Eq. injection Eq as _ <-.
      destruct (leave_outst res (cstk s) ob s1 Ho) as (sb & Hsb & _ & Em & Eg).
      exact (Rtrans _ (mg_of sb) _ (Hbody sb Hsb) (same_mg sb s1 Em Eg)). }
    destruct ob as [sb | [|l] sb | sb | |]; try exact (Hleave _ E1).
    destruct (mrun uo bo E H f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:Er.
    injection E1 as _ <-.
    apply (Rtrans _ (mg_of sb)); [exact (Hbody sb eq_refl) |].
    exact (P _ _ t' o' Er (ok_one _ Hok) s1 Ho).
  - (* if *)
    destruct (ok_if pos res he thn els Hok) as [Ht He].
    destruct (cstk s) as [|c st]; [injection E1 as _ <-; contradiction |].
    destruct (mrun uo bo E H f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t ob] eqn:Eb.
    injection E1 as _ <-.
    destruct (leave_outst res st ob s1 Ho) as (sb & Hsb & _ & Em & Eg).
    apply (Rtrans _ (mg_of sb)); [| exact (same_mg sb s1 Em Eg)].
    destruct (u32 c =? 0).
    + exact (P els _ t ob Eb He sb Hsb).
    + exact (P thn _ t ob Eb Ht sb Hsb).
  - (* br *)
    injection E1 as _ <-. cbn [outst] in Ho. subst s1. apply Rrefl.
  - (* br_if *)
    destruct (cstk s) as [|c st]; [injection E1 as _ <-; contradiction |].
    injection E1 as _ <-.
    destruct (u32 c =? 0); cbn [outst] in Ho; subst s1; exact (Rrefl (mg_of s)).
  - (* br_table *)
    destruct (cstk s) as [|c st]; [injection E1 as _ <-; contradiction |].
    injection E1 as _ <-. cbn [outst] in Ho. subst s1. exact (Rrefl (mg_of s)).
  - (* return *)
    injection E1 as _ <-. cbn [outst] in Ho. subst s1. apply Rrefl.
  - (* unreachable *)
    injection E1 as _ <-. contradiction.
  - (* a call *)
    destruct (H (NCall pos fx np nr) s) as [a|] eqn:Ha; [| injection E1 as _ <-; contradiction].
    cbn [node_run] in E1. injection E1 as _ <-.
    destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction]. subst s1.
    destruct Hok as (A & _ & _). cbn [calls1] in A.
    exact (HC pos fx np nr s a (A pos fx np nr (or_introl eq_refl)) Ha).
  - (* memory.size, memory.grow *)
    injection E1 as _ <-.
    destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction]. subst s1.
    destruct Hok as (_ & _ & C). cbn [may_grow1] in C.
    destruct wm.
    + exact (HG (C eq_refl) s).
    + exact (Rrefl (mg_of s)).
Qed.

Theorem leaf_runs : forall f, leaf_list f.
Proof.
  induction f as [|f IH]; intros ns s t o Hr Hok s' Ho; cbn [mrun] in Hr.
  - injection Hr as _ <-. contradiction.
  - destruct ns as [|n r].
    + injection Hr as _ <-. cbn [outst] in Ho. subst s'. apply Rrefl.
    + destruct (ok_cons n r Hok) as [Hn Hrest].
      destruct (mnode uo bo E H (mrun uo bo E H f) n s) as [t1 o1] eqn:E1.
      pose proof (leaf_node_step f IH n s t1 o1 E1 Hn) as Hstep.
      destruct o1 as [s2 | l s2 | s2 | |].
      * destruct (mrun uo bo E H f r s2) as [t2 o2] eqn:E2. injection Hr as _ <-.
        exact (Rtrans _ (mg_of s2) _ (Hstep s2 eq_refl) (IH r s2 t2 o2 E2 Hrest s' Ho)).
      * injection Hr as _ <-. exact (Hstep s' Ho).
      * injection Hr as _ <-. exact (Hstep s' Ho).
      * injection Hr as _ <-. contradiction.
      * injection Hr as _ <-. contradiction.
Qed.

End Leaf.

(* ══ A FUNCTION OF A MODULE ═════════════════════════════════════════════ *)

(* An execution of function `x` that ends, across which `R` holds. *)
Definition across (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (trees : Z -> option (list node)) (tbl : list Z)
  (Env : list nat -> orc) (Tgt : list nat -> nat -> Z) (R : mg -> mg -> Prop) (x : Z) : Prop :=
  forall d fuel path s0 tr o sf,
    mfun uo bo trees tbl Env Tgt d fuel path x s0 = Some (tr, o) -> end_state o = Some sf ->
    R (mg_of s0) (mg_of sf).

Theorem mfun_leaves : forall uo bo trees tbl Env Tgt (R : mg -> mg -> Prop) g tg,
  (forall a, R a a) -> (forall a b c, R a b -> R b c -> R a c) ->
  trees g = Some tg ->
  (* its calls: by index, of a function with a tree; through the table; of a
     function without a tree *)
  (forall q x np nr, In (q, x, np, nr) (calls tg) ->
     (0 <= x -> trees x <> None -> across uo bo trees tbl Env Tgt R x)
     /\ (0 <= x -> trees x = None -> forall path y, R (mg_of y) (omem (Env path) (cev y), cglo y))
     /\ (x < 0 -> forall t, In t tbl -> across uo bo trees tbl Env Tgt R t)) ->
  (* its writing instructions *)
  (forall i, In i (writes tg) -> forall s s', pstep1 uo bo i s = Some s' -> R (mg_of s) (mg_of s')) ->
  (* `memory.grow` *)
  (may_grow tg = true -> forall path y, R (mg_of y) (omem (Env path) (cev y), cglo y)) ->
  across uo bo trees tbl Env Tgt R g.
Proof.
  intros uo bo trees tbl Env Tgt R g tg Rrefl Rtrans Tg HCalls HWrites HGrow d fuel path s0 tr o sf Em Hend.
  destruct d as [|d]; [discriminate Em |].
  cbn [mfun] in Em. rewrite Tg in Em. injection Em as Em.
  match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
  refine (leaf_runs uo bo (Env path) Hd R Rrefl Rtrans
            (fun x => exists q np nr, In (q, x, np, nr) (calls tg))
            (fun i => In i (writes tg)) (may_grow tg = true) _ _ _ fuel tg s0 tr o Em _ sf (end_outst o sf Hend)).
  - (* a call *)
    intros pos x np nr y a (q & np0 & nr0 & Hin) Ha.
    destruct (HCalls q x np0 nr0 Hin) as (Hdir & Himp & Htab).
    unfold Hd in Ha. cbv beta iota in Ha.
    destruct (0 <=? x) eqn:Ex.
    + apply Z.leb_le in Ex. destruct (trees x) as [tx|] eqn:Etx.
      * unfold hand in Ha.
        destruct (mfun uo bo trees tbl Env Tgt d fuel (cev y :: path) x (GuardPartModExec.frame np y))
          as [[tr' o']|] eqn:Ef; [| discriminate Ha].
        destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
        destruct (nr <=? length (cstk sf'))%nat; [| discriminate Ha]. injection Ha as <-.
        assert (Nx : Some tx <> (None : option (list node))) by discriminate.
        exact (Hdir Ex Nx d fuel (cev y :: path) (GuardPartModExec.frame np y) tr' o' sf' Ef Ee).
      * injection Ha as <-. cbn [fst snd]. exact (Himp Ex eq_refl path y).
    + apply Z.leb_gt in Ex.
      destruct (existsb (Z.eqb (Tgt path (cev y))) tbl) eqn:Et'; [| discriminate Ha].
      apply existsb_exists in Et'. destruct Et' as (t0 & Hin0 & Eq0). apply Z.eqb_eq in Eq0.
      unfold hand in Ha.
      destruct (mfun uo bo trees tbl Env Tgt d fuel (cev y :: path) (Tgt path (cev y))
                  (GuardPartModExec.frame (np - 1) (with_stk y (tl (cstk y))))) as [[tr' o']|] eqn:Ef; [| discriminate Ha].
      destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
      destruct (nr <=? length (cstk sf'))%nat; [| discriminate Ha]. injection Ha as <-.
      assert (Hint : In (Tgt path (cev y)) tbl) by (rewrite Eq0; exact Hin0).
      exact (Htab Ex _ Hint d fuel (cev y :: path) _ tr' o' sf' Ef Ee).
  - (* a writing instruction *)
    intros i s s' Hi Hp. exact (HWrites i Hi s s' Hp).
  - (* memory.grow *)
    intros Hg y. exact (HGrow Hg path y).
  - (* the tree's calls, writes and growing are the ones spoken of *)
    split; [| split].
    + intros q x np nr Hin. exists q, np, nr. exact Hin.
    + intros i Hi. exact Hi.
    + intros Hg. exact Hg.
Qed.

(* ══ NO WRITING INSTRUCTION OF ITS OWN ══════════════════════════════════ *)

Definition writes_none (t : list node) : bool :=
  match writes t with [] => negb (may_grow t) | _ => false end.

Theorem mfun_writes_none : forall uo bo trees tbl Env Tgt (R : mg -> mg -> Prop) g tg,
  (forall a, R a a) -> (forall a b c, R a b -> R b c -> R a c) ->
  trees g = Some tg -> writes_none tg = true ->
  (forall q x np nr, In (q, x, np, nr) (calls tg) ->
     (0 <= x -> trees x <> None -> across uo bo trees tbl Env Tgt R x)
     /\ (0 <= x -> trees x = None -> forall path y, R (mg_of y) (omem (Env path) (cev y), cglo y))
     /\ (x < 0 -> forall t, In t tbl -> across uo bo trees tbl Env Tgt R t)) ->
  across uo bo trees tbl Env Tgt R g.
Proof.
  intros uo bo trees tbl Env Tgt R g tg Rrefl Rtrans Tg Hq HCalls.
  unfold writes_none in Hq. destruct (writes tg) as [|w ws] eqn:Ew; [| discriminate Hq].
  apply negb_true_iff in Hq.
  apply (mfun_leaves uo bo trees tbl Env Tgt R g tg Rrefl Rtrans Tg HCalls).
  - intros i Hi. rewrite Ew in Hi. destruct Hi.
  - intros Hg. rewrite Hq in Hg. discriminate Hg.
Qed.

(* ══ ONLY READS, THROUGH ITS CALLS TOO ══════════════════════════════════ *)

(* Every call of the tree is by index, and of a function of the list. *)
Definition calls_among (ro : list Z) (t : list node) : bool :=
  forallb (fun c => (0 <=? snd (fst (fst c))) && existsb (Z.eqb (snd (fst (fst c)))) ro) (calls t).

(* One round: the functions whose tree is writes_none and calls only functions of
   the list so far. *)
Definition tro_ok (MT : list (Z * list node)) (ro : list Z) (f : Z) : bool :=
  match tab MT f with
  | Some t => writes_none t && calls_among ro t
  | None => false
  end.

Definition tro_step (MT : list (Z * list node)) (ro : list Z) : list Z :=
  filter (tro_ok MT ro) (map fst MT).

Fixpoint tro (MT : list (Z * list node)) (k : nat) : list Z :=
  match k with
  | O => []
  | S k' => tro_step MT (tro MT k')
  end.

(* Every execution that ends leaves memory and the globals as they were. *)
Definition keeps_mg (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (trees : Z -> option (list node)) (tbl : list Z)
  (Env : list nat -> orc) (Tgt : list nat -> nat -> Z) (x : Z) : Prop :=
  across uo bo trees tbl Env Tgt (fun a b => b = a) x.

Lemma tro_tree : forall MT k x, In x (tro MT k) -> exists t, tab MT x = Some t.
Proof.
  intros MT k x Hx. destruct k as [|k]; [destruct Hx |].
  cbn [tro] in Hx. unfold tro_step in Hx. apply filter_In in Hx. destruct Hx as [_ Hok].
  unfold tro_ok in Hok. destruct (tab MT x) as [t|]; [exists t; reflexivity | discriminate Hok].
Qed.

Theorem tro_keeps : forall uo bo tbl Env Tgt MT k x,
  In x (tro MT k) -> keeps_mg uo bo (tab MT) tbl Env Tgt x.
Proof.
  intros uo bo tbl Env Tgt MT.
  induction k as [|k IH]; intros x Hx; [destruct Hx |].
  cbn [tro] in Hx. unfold tro_step in Hx. apply filter_In in Hx. destruct Hx as [_ Hok].
  unfold tro_ok in Hok. destruct (tab MT x) as [t|] eqn:Tx; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [Hq Hci].
  unfold keeps_mg.
  apply (mfun_writes_none uo bo (tab MT) tbl Env Tgt (fun a b => b = a) x t).
  - intros a. reflexivity.
  - intros a b c Hab Hbc. rewrite Hbc. exact Hab.
  - exact Tx.
  - exact Hq.
  - intros q y np nr Hy.
    unfold calls_among in Hci. rewrite forallb_forall in Hci. specialize (Hci (q, y, np, nr) Hy).
    cbn [fst snd] in Hci. apply andb_prop in Hci. destruct Hci as [H0 Hro].
    apply Z.leb_le in H0. apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z.
    pose proof (IH y Hz) as Ky. unfold keeps_mg in Ky.
    split; [intros _ _; exact Ky |].
    split.
    + intros _ En. exfalso. destruct (tro_tree MT k y Hz) as (t2 & E2). rewrite E2 in En. discriminate En.
    + intros Hneg. lia.
Qed.

(* A call of such a function is a step of the chain that changes nothing. *)
Theorem calls_tro : forall uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 k f path loc ev s',
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  In f (tro (module_trees wasm) k) ->
  ends uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 k f path loc ev s' Hc Hin (d & fuel & tr & o & Em & Hend).
  pose proof (tro_keeps uo bo tbl Env Tgt (module_trees wasm) k f Hin d fuel path _ tr o s' Em Hend) as Ek.
  unfold mg_of in Ek. cbn [cmem cglo] in Ek. injection Ek as -> ->. exact Hc.
Qed.

(* The first round: a writes_none tree that calls nothing. *)
Lemma tro_one : forall MT f t,
  In f (map fst MT) -> tab MT f = Some t -> writes_none t = true -> calls t = [] -> In f (tro MT 1).
Proof.
  intros MT f t Hin Tf Hq Hc. cbn [tro]. unfold tro_step. apply filter_In. split; [exact Hin |].
  unfold tro_ok. rewrite Tf, Hq. unfold calls_among. rewrite Hc. reflexivity.
Qed.

(* The rounds only add: a function of one round is of the next. *)
Lemma calls_among_mono : forall ro ro' t, (forall x, In x ro -> In x ro') -> calls_among ro t = true -> calls_among ro' t = true.
Proof.
  intros ro ro' t Hsub Hc. unfold calls_among in *. rewrite forallb_forall in *. intros c Hin.
  specialize (Hc c Hin). apply andb_prop in Hc. destruct Hc as [H0 Hro]. rewrite H0. cbn [andb].
  apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply existsb_exists. exists z.
  split; [exact (Hsub z Hz) | exact Ez].
Qed.

Lemma tro_mono : forall MT k x, In x (tro MT k) -> In x (tro MT (S k)).
Proof.
  intros MT. induction k as [|k IH]; intros x Hx; [destruct Hx |].
  cbn [tro] in *. unfold tro_step in *. apply filter_In in Hx. destruct Hx as [Hin Hok].
  apply filter_In. split; [exact Hin |].
  unfold tro_ok in *. destruct (tab MT x) as [t|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [Hq Hci]. rewrite Hq. cbn [andb].
  exact (calls_among_mono _ _ t IH Hci).
Qed.

(* A module of three functions and one page of memory (GuardPartReadOnly.v's
   example): function 0 loads; function 1 stores; function 2 calls function 0
   twice and function 1 once. Function 0 is in every round from the first;
   function 2 calls function 1, which writes, and is in none. *)
Example ex_tro : tro (module_trees ex_ro_mod) 3 = [0].
Proof. vm_compute. reflexivity. Qed.

Print Assumptions leaf_runs.
Print Assumptions mfun_leaves.
Print Assumptions mfun_writes_none.
Print Assumptions tro_keeps.
Print Assumptions calls_tro.
Print Assumptions tro_mono.
Print Assumptions ex_tro.
