(* GuardPartTrail.v -- ALONG THE EVENTS OF A RUN.

   GuardPartLeaves.v's `mfun_leaves` carries a relation of memory and the
   globals across a function, and asks it of every writing instruction IN
   WHATEVER STATE: a store is then no step, for where it writes is on its
   stack. Here a statement is carried ALONG THE EVENTS of the reference run,
   one event at a time, and what is asked of an instruction is asked in the
   state the run came to it in, with the events before it at hand.

     ncalls              where the instructions of a tree that are no calls
                         start; `ncalls_apart`: in a tree whose instructions
                         start at different bytes, none of them is where a
                         call starts.

     steps_ok, walk      `J pre a`: of the events before (`pre`) and of
                         memory and the globals (`a`). When it holds where a
                         list of instructions is entered, and goes from the
                         state of each event to what the instruction there
                         leaves -- an instruction that writes neither memory
                         nor a global: the same memory and globals, one event
                         more; a store, a copy, a fill, a `global.set`: what
                         it leaves; a call: what the table of answers gives
                         for it -- then it holds where the list ends, of all
                         its events. `memory.grow` is not gone through: the
                         list is asked to hold none.

   Of the REFERENCE run (GuardWasmRef.v's `run`, a table of answers for the
   calls): GuardPartModExec.v's `sim` gives, for the module's own execution
   of a function that ended in a state, the table of answers under which the
   reference run is that execution. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartModBack GuardPartModMono GuardPartHeap
  GuardPartHeapAlloc GuardPartHeapSeq GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves GuardPartLeafSteps
  GuardPartOwnShape.
Import ListNotations.
Open Scope Z_scope.

(* ══ WHERE THE INSTRUCTIONS THAT ARE NO CALLS START ═════════════════════ *)

Fixpoint ncalls1 (n : node) : list nat :=
  match n with
  | NCall _ _ _ _ => []
  | NBlock p _ body => p :: flat_map ncalls1 body
  | NLoop p _ body => p :: flat_map ncalls1 body
  | NIf p _ _ thn els => p :: flat_map ncalls1 thn ++ flat_map ncalls1 els
  | _ => [npos n]
  end.

Definition ncalls (ns : list node) : list nat := flat_map ncalls1 ns.

Lemma ncalls_poss_all : forall b,
  Forall (fun n => forall q, In q (ncalls1 n) -> In q (poss1 n)) b ->
  forall q, In q (flat_map ncalls1 b) -> In q (flat_map poss1 b).
Proof.
  induction b as [|n r IH]; intros Hall q Hin; [destruct Hin |].
  cbn [flat_map] in *. inversion Hall as [| n' r' Hn Hr]; subst.
  apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
  - left. exact (Hn q Hin).
  - right. exact (IH Hr q Hin).
Qed.

Lemma ncalls1_poss : forall n q, In q (ncalls1 n) -> In q (poss1 n).
Proof.
  apply (each_node (fun n => forall q, In q (ncalls1 n) -> In q (poss1 n))).
  - intros p res body Hb q Hin. cbn [ncalls1 poss1] in *. destruct Hin as [E | Hin]; [left; exact E | right].
    exact (ncalls_poss_all body Hb q Hin).
  - intros p res body Hb q Hin. cbn [ncalls1 poss1] in *. destruct Hin as [E | Hin]; [left; exact E | right].
    exact (ncalls_poss_all body Hb q Hin).
  - intros p res he thn els Ht He q Hin. cbn [ncalls1 poss1] in *. destruct Hin as [E | Hin]; [left; exact E | right].
    apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
    + left. exact (ncalls_poss_all thn Ht q Hin).
    + right. exact (ncalls_poss_all els He q Hin).
  - intros n. destruct n; try exact I; intros q Hin; cbn [ncalls1] in Hin; cbn [poss1]; try exact Hin.
    destruct Hin.
Qed.

Lemma ncalls_poss : forall ns q, In q (ncalls ns) -> In q (poss ns).
Proof.
  intros ns. apply ncalls_poss_all. apply Forall_forall. intros n _. exact (ncalls1_poss n).
Qed.

(* An instruction that is no control starts where no call does. *)
Lemma plains_ncalls_all : forall b,
  Forall (fun n => forall q i, In (q, i) (plains1 n) -> In q (ncalls1 n)) b ->
  forall q i, In (q, i) (flat_map plains1 b) -> In q (flat_map ncalls1 b).
Proof.
  induction b as [|n r IH]; intros Hall q i Hin; [destruct Hin |].
  cbn [flat_map] in *. inversion Hall as [| n' r' Hn Hr]; subst.
  apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
  - left. exact (Hn q i Hin).
  - right. exact (IH Hr q i Hin).
Qed.

Lemma plains1_ncalls : forall n q i, In (q, i) (plains1 n) -> In q (ncalls1 n).
Proof.
  apply (each_node (fun n => forall q i, In (q, i) (plains1 n) -> In q (ncalls1 n))).
  - intros p res body Hb q i Hin. cbn [ncalls1 plains1] in *. right. exact (plains_ncalls_all body Hb q i Hin).
  - intros p res body Hb q i Hin. cbn [ncalls1 plains1] in *. right. exact (plains_ncalls_all body Hb q i Hin).
  - intros p res he thn els Ht He q i Hin. cbn [ncalls1 plains1] in *. right.
    apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
    + left. exact (plains_ncalls_all thn Ht q i Hin).
    + right. exact (plains_ncalls_all els He q i Hin).
  - intros n. destruct n; try exact I; intros q i0 Hin; cbn [plains1] in Hin; try (destruct Hin; fail).
    destruct Hin as [E | []]. injection E as <- _. cbn [ncalls1 npos]. left. reflexivity.
Qed.

Lemma plains_ncalls : forall ns q i, In (q, i) (plains ns) -> In q (ncalls ns).
Proof.
  intros ns. apply plains_ncalls_all. apply Forall_forall. intros n _. exact (plains1_ncalls n).
Qed.

(* In a tree whose instructions start at different bytes, a call starts where
   no other instruction does. *)
Definition apart1 (n : node) : Prop :=
  NoDup (poss1 n) -> forall q x np nr, In q (ncalls1 n) -> In (q, x, np, nr) (calls1 n) -> False.

Lemma apart_all : forall b, Forall apart1 b ->
  NoDup (flat_map poss1 b) ->
  forall q x np nr, In q (flat_map ncalls1 b) -> In (q, x, np, nr) (flat_map calls1 b) -> False.
Proof.
  induction b as [|n r IH]; intros Hall ND q x np nr Hq Hc; [destruct Hq |].
  cbn [flat_map] in *. inversion Hall as [| n' r' Hn Hr]; subst.
  pose proof (NoDup_app_remove_r _ _ ND) as NDn. pose proof (NoDup_app_remove_l _ _ ND) as NDr.
  apply in_app_or in Hq. apply in_app_or in Hc.
  destruct Hq as [Hq | Hq]; destruct Hc as [Hc | Hc].
  - exact (Hn NDn q x np nr Hq Hc).
  - exact (nodup_app_disj _ _ _ q ND (ncalls1_poss n q Hq) (calls_poss r q x np nr Hc)).
  - exact (nodup_app_disj _ _ _ q ND (calls1_poss n q x np nr Hc) (ncalls_poss r q Hq)).
  - exact (IH Hr NDr q x np nr Hq Hc).
Qed.

Lemma apart_node : forall n, apart1 n.
Proof.
  apply (each_node apart1).
  - intros p res body Hb ND q x np nr Hq Hc. cbn [poss1 ncalls1 calls1] in *.
    inversion ND as [| p' l' Hp NDb]; subst. destruct Hq as [<- | Hq].
    + apply Hp. exact (calls_poss body _ x np nr Hc).
    + exact (apart_all body Hb NDb q x np nr Hq Hc).
  - intros p res body Hb ND q x np nr Hq Hc. cbn [poss1 ncalls1 calls1] in *.
    inversion ND as [| p' l' Hp NDb]; subst. destruct Hq as [<- | Hq].
    + apply Hp. exact (calls_poss body _ x np nr Hc).
    + exact (apart_all body Hb NDb q x np nr Hq Hc).
  - intros p res he thn els Ht He ND q x np nr Hq Hc. cbn [poss1 ncalls1 calls1] in *.
    inversion ND as [| p' l' Hp NDb]; subst.
    pose proof (NoDup_app_remove_r _ _ NDb) as NDt. pose proof (NoDup_app_remove_l _ _ NDb) as NDe.
    apply in_app_or in Hc. destruct Hq as [<- | Hq].
    + apply Hp. apply in_or_app.
      destruct Hc as [Hc | Hc]; [left; exact (calls_poss thn _ x np nr Hc) | right; exact (calls_poss els _ x np nr Hc)].
    + apply in_app_or in Hq. destruct Hq as [Hq | Hq]; destruct Hc as [Hc | Hc].
      * exact (apart_all thn Ht NDt q x np nr Hq Hc).
      * exact (nodup_app_disj _ _ _ q NDb (ncalls_poss thn q Hq) (calls_poss els q x np nr Hc)).
      * exact (nodup_app_disj _ _ _ q NDb (calls_poss thn q x np nr Hc) (ncalls_poss els q Hq)).
      * exact (apart_all els He NDe q x np nr Hq Hc).
  - intros n. destruct n; try exact I; intros ND q x0 np0 nr0 Hq Hc; cbn [ncalls1 calls1] in *;
      try (destruct Hc; fail). destruct Hq.
Qed.

Theorem ncalls_apart : forall ns, NoDup (poss ns) ->
  forall q x np nr, In q (ncalls ns) -> In (q, x, np, nr) (calls ns) -> False.
Proof.
  intros ns. apply apart_all. apply Forall_forall. intros n _. exact (apart_node n).
Qed.

(* ══ ALONG THE EVENTS ═══════════════════════════════════════════════════ *)

Section Along.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* Of the events before, and of memory and the globals. *)
Variable J : trace -> mg -> Prop.

(* What is asked at each event of `t` (the events before `t`: `pre`), of the
   instruction there: one that starts where no call does (`NC`) and writes
   nothing leaves memory and the globals as they were, one event more; one
   that writes (`PL`) leaves what it leaves; a call (`CL`) leaves what the
   table of answers gives for it. *)
Definition steps_ok (pre : trace) (NC : list nat) (PL : list (nat * plain)) (CL : list (nat * Z * nat * nat))
  (t : trace) : Prop :=
  (forall t1 q y t2, t = t1 ++ (q, y) :: t2 -> In q NC ->
     J (pre ++ t1) (mg_of y) -> J (pre ++ t1 ++ [(q, y)]) (mg_of y))
  /\ (forall t1 q i y t2 s', t = t1 ++ (q, y) :: t2 -> In (q, i) PL -> qplain i = false ->
        pstep1 uo bo i y = Some s' -> J (pre ++ t1) (mg_of y) -> J (pre ++ t1 ++ [(q, y)]) (mg_of s'))
  /\ (forall t1 q x np nr y t2, t = t1 ++ (q, y) :: t2 -> In (q, x, np, nr) CL -> (np <= length (cstk y))%nat ->
        J (pre ++ t1) (mg_of y) -> J (pre ++ t1 ++ [(q, y)]) (omem O (cev y), oglo O (cev y))).

(* The same of a part of the events, and of fewer instructions. *)
Lemma steps_sub : forall pre NC PL CL t ta t' tb NC' PL' CL' pre',
  steps_ok pre NC PL CL t -> t = ta ++ t' ++ tb -> pre' = pre ++ ta ->
  incl NC' NC -> incl PL' PL -> incl CL' CL ->
  steps_ok pre' NC' PL' CL' t'.
Proof.
  intros pre NC PL CL t ta t' tb NC' PL' CL' pre' (H1 & H2 & H3) Et -> I1 I2 I3.
  split; [| split].
  - intros t1 q y t2 E Hq Hj.
    assert (Et' : t = (ta ++ t1) ++ (q, y) :: t2 ++ tb).
    { rewrite Et, E. rewrite <- !app_assoc. reflexivity. }
    pose proof (H1 (ta ++ t1) q y (t2 ++ tb) Et' (I1 q Hq)) as K.
    rewrite <- !app_assoc in K. rewrite <- !app_assoc in Hj. rewrite <- !app_assoc. exact (K Hj).
  - intros t1 q i y t2 s' E Hq Hw Hp Hj.
    assert (Et' : t = (ta ++ t1) ++ (q, y) :: t2 ++ tb).
    { rewrite Et, E. rewrite <- !app_assoc. reflexivity. }
    pose proof (H2 (ta ++ t1) q i y (t2 ++ tb) s' Et' (I2 _ Hq) Hw Hp) as K.
    rewrite <- !app_assoc in K. rewrite <- !app_assoc in Hj. rewrite <- !app_assoc. exact (K Hj).
  - intros t1 q x np nr y t2 E Hq Hnp Hj.
    assert (Et' : t = (ta ++ t1) ++ (q, y) :: t2 ++ tb).
    { rewrite Et, E. rewrite <- !app_assoc. reflexivity. }
    pose proof (H3 (ta ++ t1) q x np nr y (t2 ++ tb) Et' (I3 _ Hq) Hnp) as K.
    rewrite <- !app_assoc in K. rewrite <- !app_assoc in Hj. rewrite <- !app_assoc. exact (K Hj).
Qed.

Definition walk_list (f : nat) : Prop :=
  forall ns s t o pre, run uo bo O f ns s = (t, o) -> may_grow ns = false ->
    J pre (mg_of s) -> steps_ok pre (ncalls ns) (plains ns) (calls ns) t ->
    forall s', outst o s' -> J (pre ++ t) (mg_of s').

Definition walk_node (f : nat) : Prop :=
  forall n s t o pre, node_run uo bo O (run uo bo O f) n s = (t, o) -> may_grow1 n = false ->
    J pre (mg_of s) -> steps_ok pre (ncalls1 n) (plains1 n) (calls1 n) t ->
    forall s', outst o s' -> J (pre ++ t) (mg_of s').

(* The event of an instruction that starts where no call does and leaves
   memory and the globals as they were. *)
Lemma head_stays : forall pre NC PL CL pos s t2,
  steps_ok pre NC PL CL ((pos, s) :: t2) -> In pos NC -> J pre (mg_of s) -> J (pre ++ [(pos, s)]) (mg_of s).
Proof.
  intros pre NC PL CL pos s t2 (H1 & _ & _) Hin Hj.
  pose proof (H1 [] pos s t2 eq_refl Hin) as K. rewrite app_nil_r in K. exact (K Hj).
Qed.

Lemma walk_node_step : forall f, walk_list f -> walk_node f.
Proof.
  intros f IH n s t o pre E Hg Hj Hst.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E.
  - (* not control *)
    injection E as <- <-. intros s' Ho.
    destruct (pstep1 uo bo i s) as [s1|] eqn:Ei; cbn [outst] in Ho; [| contradiction]. subst s1.
    destruct (qplain i) eqn:Eq.
    + rewrite (plain_keeps uo bo i s s' Eq Ei).
      exact (head_stays pre _ _ _ pos s [] Hst (or_introl eq_refl) Hj).
    + destruct Hst as (_ & H2 & _).
      pose proof (H2 [] pos i s [] s' eq_refl (or_introl eq_refl) Eq Ei) as K. rewrite app_nil_r in K. exact (K Hj).
  - (* a block *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb. injection E as <- <-.
    intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & _ & Em & Eg).
    pose proof (head_stays pre _ _ _ pos s tb Hst (or_introl eq_refl) Hj) as K.
    assert (Hsub : steps_ok (pre ++ [(pos, s)]) (ncalls body) (plains body) (calls body) tb).
    { apply (steps_sub pre _ _ _ ((pos, s) :: tb) [(pos, s)] tb [] _ _ _ _ Hst).
      - cbn [app]. rewrite app_nil_r. reflexivity.
      - reflexivity.
      - intros q Hq. right. exact Hq.
      - intros e He. exact He.
      - intros e He. exact He. }
    pose proof (IH body (with_stk s []) tb ob (pre ++ [(pos, s)]) Eb Hg K Hsub sb Hsb) as Kb.
    rewrite <- app_assoc in Kb. cbn [app] in Kb.
    unfold mg_of in *. rewrite Em, Eg. exact Kb.
  - (* a loop *)
    destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb.
    assert (Hleave : forall t' o', ((pos, s) :: tb, leave res (cstk s) ob) = (t', o') ->
              steps_ok pre (ncalls1 (NLoop pos res body)) (plains1 (NLoop pos res body))
                       (calls1 (NLoop pos res body)) t' ->
              forall s', outst o' s' -> J (pre ++ t') (mg_of s')).
    { intros t' o' E' Hst'. injection E' as <- <-.
      intros s' Hs'. destruct (leave_outst res (cstk s) ob s' Hs') as (sb & Hsb & _ & Em & Eg).
      pose proof (head_stays pre _ _ _ pos s tb Hst' (or_introl eq_refl) Hj) as K.
      assert (Hsub : steps_ok (pre ++ [(pos, s)]) (ncalls body) (plains body) (calls body) tb).
      { apply (steps_sub pre _ _ _ ((pos, s) :: tb) [(pos, s)] tb [] _ _ _ _ Hst').
        - cbn [app]. rewrite app_nil_r. reflexivity.
        - reflexivity.
        - intros q Hq. right. exact Hq.
        - intros e He. exact He.
        - intros e He. exact He. }
      pose proof (IH body (with_stk s []) tb ob (pre ++ [(pos, s)]) Eb Hg K Hsub sb Hsb) as Kb.
      rewrite <- app_assoc in Kb. cbn [app] in Kb.
      unfold mg_of in *. rewrite Em, Eg. exact Kb. }
    destruct ob as [sb | [|l] sb | sb | |]; try exact (Hleave t o E Hst).
    (* a branch to the loop: its body once more *)
    clear Hleave.
    destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:Er.
    injection E as <- <-. intros s' Hs'.
    pose proof (head_stays pre _ _ _ pos s (tb ++ t') Hst (or_introl eq_refl) Hj) as K.
    assert (Hsub : steps_ok (pre ++ [(pos, s)]) (ncalls body) (plains body) (calls body) tb).
    { apply (steps_sub pre _ _ _ ((pos, s) :: tb ++ t') [(pos, s)] tb t' _ _ _ _ Hst).
      - reflexivity.
      - reflexivity.
      - intros q Hq. right. exact Hq.
      - intros e He. exact He.
      - intros e He. exact He. }
    pose proof (IH body (with_stk s []) tb (OBr 0 sb) (pre ++ [(pos, s)]) Eb Hg K Hsub sb eq_refl) as Kb.
    rewrite <- app_assoc in Kb. cbn [app] in Kb.
    assert (Hsub2 : steps_ok (pre ++ (pos, s) :: tb) (ncalls [NLoop pos res body]) (plains [NLoop pos res body])
                             (calls [NLoop pos res body]) t').
    { apply (steps_sub pre _ _ _ ((pos, s) :: tb ++ t') ((pos, s) :: tb) t' [] _ _ _ _ Hst).
      - cbn [app]. rewrite app_nil_r. reflexivity.
      - reflexivity.
      - intros q Hq. unfold ncalls in Hq. cbn [flat_map] in Hq. rewrite app_nil_r in Hq. exact Hq.
      - intros e He. exact (plains_one _ _ He).
      - intros e He. unfold calls in He. cbn [flat_map] in He. rewrite app_nil_r in He. exact He. }
    assert (Hg2 : may_grow [NLoop pos res body] = false).
    { unfold may_grow. cbn [existsb]. rewrite orb_false_r. exact Hg. }
    pose proof (IH [NLoop pos res body] (with_stk sb (cstk s)) t' o' (pre ++ (pos, s) :: tb) Er Hg2 Kb Hsub2 s' Hs')
      as Kl.
    rewrite <- app_assoc in Kl. cbn [app] in Kl. exact Kl.
  - (* an `if` *)
    destruct (cstk s) as [|c st].
    + injection E as <- <-. intros s' Ho. cbn [outst] in Ho. contradiction.
    + destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob] eqn:Eb.
      injection E as <- <-.
      intros s' Hs'. destruct (leave_outst res st ob s' Hs') as (sb & Hsb & _ & Em & Eg).
      pose proof (head_stays pre _ _ _ pos s tb Hst (or_introl eq_refl) Hj) as K.
      cbn [may_grow1] in Hg. apply orb_false_elim in Hg. destruct Hg as [Hgt Hge].
      assert (Hgc : may_grow (if u32 c =? 0 then els else thn) = false).
      { destruct (u32 c =? 0); [exact Hge | exact Hgt]. }
      assert (Hsub : steps_ok (pre ++ [(pos, s)]) (ncalls (if u32 c =? 0 then els else thn))
                              (plains (if u32 c =? 0 then els else thn))
                              (calls (if u32 c =? 0 then els else thn)) tb).
      { apply (steps_sub pre _ _ _ ((pos, s) :: tb) [(pos, s)] tb [] _ _ _ _ Hst).
        - cbn [app]. rewrite app_nil_r. reflexivity.
        - reflexivity.
        - intros q Hq. cbn [ncalls1]. right. apply in_or_app. destruct (u32 c =? 0); [right | left]; exact Hq.
        - intros e He. cbn [plains1]. apply in_or_app. destruct (u32 c =? 0); [right | left]; exact He.
        - intros e He. cbn [calls1]. apply in_or_app. destruct (u32 c =? 0); [right | left]; exact He. }
      pose proof (IH _ (with_stk s []) tb ob (pre ++ [(pos, s)]) Eb Hgc K Hsub sb Hsb) as Kb.
      rewrite <- app_assoc in Kb. cbn [app] in Kb.
      unfold mg_of in *. rewrite Em, Eg. exact Kb.
  - (* `br` *)
    injection E as <- <-. intros s' Ho. cbn [outst] in Ho. subst s'.
    exact (head_stays pre _ _ _ pos s [] Hst (or_introl eq_refl) Hj).
  - (* `br_if` *)
    destruct (cstk s) as [|c st]; injection E as <- <-; intros s' Ho.
    + cbn [outst] in Ho. contradiction.
    + destruct (u32 c =? 0); cbn [outst] in Ho; subst s';
        exact (head_stays pre _ _ _ pos s [] Hst (or_introl eq_refl) Hj).
  - (* `br_table` *)
    destruct (cstk s) as [|c st]; injection E as <- <-; intros s' Ho.
    + cbn [outst] in Ho. contradiction.
    + cbn [outst] in Ho. subst s'. exact (head_stays pre _ _ _ pos s [] Hst (or_introl eq_refl) Hj).
  - (* `return` *)
    injection E as <- <-. intros s' Ho. cbn [outst] in Ho. subst s'.
    exact (head_stays pre _ _ _ pos s [] Hst (or_introl eq_refl) Hj).
  - (* `unreachable` *)
    injection E as <- <-. intros s' Ho. cbn [outst] in Ho. contradiction.
  - (* a call *)
    injection E as <- <-. intros s' Ho.
    destruct (np <=? length (cstk s))%nat eqn:Enp; cbn [outst] in Ho; [| contradiction]. subst s'.
    destruct Hst as (_ & _ & H3).
    pose proof (H3 [] pos fx np nr s [] eq_refl (or_introl eq_refl) (proj1 (Nat.leb_le _ _) Enp)) as K.
    rewrite app_nil_r in K. exact (K Hj).
  - (* `memory.size` *)
    cbn [may_grow1] in Hg. subst wm.
    injection E as <- <-. intros s' Ho.
    destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction]. subst s'.
    exact (head_stays pre _ _ _ pos s [] Hst (or_introl eq_refl) Hj).
Qed.

Theorem walk : forall f, walk_list f.
Proof.
  induction f as [|f IH]; intros ns s t o pre Hr Hg Hj Hst s' Hs'; cbn [run] in Hr.
  - injection Hr as <- <-. cbn [outst] in Hs'. contradiction.
  - destruct ns as [|n r].
    + injection Hr as <- <-. cbn [outst] in Hs'. subst s'. rewrite app_nil_r. exact Hj.
    + unfold may_grow in Hg. cbn [existsb] in Hg. apply orb_false_elim in Hg. destruct Hg as [Hg1 Hg2].
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      assert (Hone : forall tb, t = t1 ++ tb -> forall s1, outst o1 s1 -> J (pre ++ t1) (mg_of s1)).
      { intros tb Et s1 H1.
        apply (walk_node_step f IH n s t1 o1 pre E1 Hg1 Hj); [| exact H1].
        apply (steps_sub pre _ _ _ t [] t1 tb _ _ _ _ Hst).
        - exact Et.
        - symmetry. apply app_nil_r.
        - intros q Hq. unfold ncalls. cbn [flat_map]. apply in_or_app. left. exact Hq.
        - intros e He. exact (plains_first n r e He).
        - intros e He. unfold calls. cbn [flat_map]. apply in_or_app. left. exact He. }
      destruct o1 as [s2 | l s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as <- <-.
        pose proof (Hone t2 eq_refl s2 eq_refl) as K1.
        rewrite app_assoc.
        apply (IH r s2 t2 o2 (pre ++ t1) E2 Hg2 K1); [| exact Hs'].
        apply (steps_sub pre _ _ _ (t1 ++ t2) t1 t2 [] _ _ _ _ Hst).
        -- rewrite app_nil_r. reflexivity.
        -- reflexivity.
        -- intros q Hq. unfold ncalls. cbn [flat_map]. apply in_or_app. right. exact Hq.
        -- intros e He. exact (plains_rest n r e He).
        -- intros e He. unfold calls. cbn [flat_map]. apply in_or_app. right. exact He.
      * injection Hr as <- <-. exact (Hone [] (eq_sym (app_nil_r _)) s' Hs').
      * injection Hr as <- <-. exact (Hone [] (eq_sym (app_nil_r _)) s' Hs').
      * injection Hr as <- <-. cbn [outst] in Hs'. contradiction.
      * injection Hr as <- <-. cbn [outst] in Hs'. contradiction.
Qed.

End Along.

(* ══ A FUNCTION THAT STORES ONLY INTO WHAT IT ALLOCATED ═════════════════ *)

(* The shape is GuardPartOwnShape.v's `own_only` (a file that needs develop's
   files only, so that the fifth rule's statements can compute it). Its two
   readings of a tree are GuardPartLeaves.v's. *)
Lemma lone_plain_is : forall i, lone_plain i = qplain i.
Proof. intros i. destruct i; reflexivity. Qed.

Lemma lone_grow_all : forall b,
  Forall (fun n => lone_grow1 n = may_grow1 n) b -> existsb lone_grow1 b = existsb may_grow1 b.
Proof.
  induction b as [|n r IH]; intros Hall; [reflexivity |].
  inversion Hall as [| n' r' Hn Hr]; subst. cbn [existsb]. rewrite Hn, (IH Hr). reflexivity.
Qed.

Lemma lone_grow1_is : forall n, lone_grow1 n = may_grow1 n.
Proof.
  apply (each_node (fun n => lone_grow1 n = may_grow1 n)).
  - intros p res body Hb. cbn [lone_grow1 may_grow1]. exact (lone_grow_all body Hb).
  - intros p res body Hb. cbn [lone_grow1 may_grow1]. exact (lone_grow_all body Hb).
  - intros p res he thn els Ht He. cbn [lone_grow1 may_grow1].
    rewrite (lone_grow_all thn Ht), (lone_grow_all els He). reflexivity.
  - intros n. destruct n; try exact I; reflexivity.
Qed.

Lemma lone_grow_is : forall ns, lone_grow ns = may_grow ns.
Proof.
  intros ns. unfold lone_grow, may_grow. apply lone_grow_all. apply Forall_forall. intros n _. exact (lone_grow1_is n).
Qed.

Lemma own_store_writes : forall want q i,
  own_store want (q, i) = true -> qplain i = false ->
  exists op ofs w l,
    i = QStore op ofs /\ width op = Some w /\ 12 <= ofs /\ In (Z.of_nat q, 1%nat, l) want
    /\ forall r, In r l -> exists n, r = SSized n /\ 0 <= n < 2147483648 /\ ofs + w <= 12 + n.
Proof.
  intros want q i H Hq. unfold own_store in H. cbn [fst snd] in H.
  destruct i as [ | l0 | l0 | l0 | g0 | g0 | z | z | op | op | op ofs | op ofs | | | | ];
    cbn [qplain lone_plain] in Hq, H; try discriminate Hq; try discriminate H.
  destruct (width op) as [w|] eqn:Ew; [| discriminate H].
  apply andb_prop in H. destruct H as [H12 Hex]. apply Z.leb_le in H12.
  apply existsb_exists in Hex. destruct Hex as ([[p k] l] & Hin & Hc). cbn [fst snd] in Hc.
  apply andb_prop in Hc. destruct Hc as [Hc Hall]. apply andb_prop in Hc. destruct Hc as [Hp Hk].
  apply Z.eqb_eq in Hp. apply Nat.eqb_eq in Hk. subst p k.
  exists op, ofs, w, l. split; [reflexivity |]. split; [exact Ew |]. split; [exact H12 |]. split; [exact Hin |].
  intros r Hr. unfold sized_all in Hall. apply andb_prop in Hall. destruct Hall as [_ Hall].
  rewrite forallb_forall in Hall. specialize (Hall r Hr).
  destruct r as [| j | c | n]; try discriminate Hall.
  exists n. split; [reflexivity |].
  apply andb_prop in Hall. destruct Hall as [Hall H3]. apply andb_prop in Hall. destruct Hall as [H1 H2].
  apply Z.leb_le in H1. apply Z.ltb_lt in H2. apply Z.leb_le in H3. split; [lia | exact H3].
Qed.

Section Own.

Variable wasm : list Z.
Variable al gl : Z.
Variable ta tf : list node.
Hypothesis Ta : tab (module_trees wasm) al = Some ta.
Hypothesis Hgl : first_gget ta = Some gl.
Hypothesis Hsh : alloc_shape (module_trees wasm) al = true.
Hypothesis NDf : NoDup (poss tf).

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.
Hypothesis Hclz : clz_means uo.

Variable B : Z.
Variable mem glo : Z -> Z.
Variable os : list obj.
Variable L0 : blk -> Prop.
Variable F0 : Z -> list Z.
Hypothesis W0 : world B L0 F0 mem (u32 (glo gl)) os.

(* The table of answers of the run, and the objects the function was entered
   with. *)
Variable Or : orc.
Variable osA : list obj.

(* WHAT IS CARRIED ALONG THE EVENTS. Memory and the globals are a state of
   the chain from `mem`, `glo`, `os`; and for every event before that is a
   call of the allocator by `tf` (with `n0` on top of the stack): what the
   table of answers gives for that call is the pointer of a LIVE OBJECT of
   the chain's list, whose capacity word is `n0` or more. And every live
   object the function was entered with (`osA`) is, at its pointer, a live
   object of the list still: nothing is given up. *)
Definition owned (pre : trace) (a : mg) : Prop :=
  exists os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (fst a) (snd a) os1
    /\ (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) pre -> cstk y = n0 :: rest ->
         exists o, In o os1 /\ olive o = true /\ u32 (optr o) = u32 (oval Or (cev y) 0%nat)
                   /\ u32 n0 <= word (fst a) (u32 (optr o) + 8))
    /\ forall o, In o osA -> olive o = true ->
         exists o', In o' os1 /\ olive o' = true /\ u32 (optr o') = u32 (optr o).

(* One event more, at an instruction that is no call. *)
Lemma owned_stay : forall pre q y a, In q (ncalls tf) -> owned pre a -> owned (pre ++ [(q, y)]) a.
Proof.
  intros pre q y a Hq (os1 & Hc & Hall & Hkeep). exists os1. split; [exact Hc |]. split; [| exact Hkeep].
  intros q' np y' n0 rest Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  - exact (Hall q' np y' n0 rest Hcl Hin Est).
  - injection E as <- <-. exfalso. exact (ncalls_apart tf NDf q al np 1%nat Hq Hcl).
Qed.

(* What the allocator's own run leaves, where the module's execution of it
   ended (GuardPartHeapAlloc.v's `alloc_heap_run`, said of the execution as
   GuardPartHeapWorld.v's world theorem takes it): a block of a class `c`
   that holds `n` bytes after its header, off every block that was live, its
   capacity word written; and every byte outside the heads and that header
   as it was. *)
Lemma alloc_left : forall L1 F1 mem1 glo1 path e n s' r rest,
  heap_inv B L1 F1 mem1 (u32 (glo1 gl)) ->
  ends uo bo wasm tbl Env Tgt al (floc 1 [n]) mem1 glo1 s' (e :: path) 0%nat -> cstk s' = r :: rest ->
  al_ok uo Env gl path e mem1 glo1 n ->
  exists c, 0 <= c < 13 /\ u32 n + 12 <= bsz c
    /\ (forall b, L1 b -> off (u32 r, c) b) /\ 100 <= u32 r
    /\ word (cmem s') (u32 r + 8) = bsz c - 12
    /\ (forall z, ~ (48 <= z < 100) -> ~ (u32 r <= z < u32 r + 12) -> cmem s' z = mem1 z).
Proof.
  intros L1 F1 mem1 glo1 path e n s' r rest Inv He Est Hal.
  destruct (alloc_heap_run wasm al Hsh) as (ta' & gl' & Ta' & Hgl' & Hrun).
  pose proof (one_frontier (module_trees wasm) al ta ta' gl gl' Ta Hgl Ta' Hgl') as Egl. subst gl'.
  assert (Eta : ta' = ta) by (rewrite Ta in Ta'; injection Ta' as E; symmetry; exact E). subst ta'.
  destruct Hal as (Hov & Hcl & Hrm).
  destruct (Hrun uo bo (Env (e :: path)) B L1 F1 mem1 glo1 n Hclz Inv Hov Hcl Hrm)
    as (c & r' & A & gA & F' & Hto & Hc' & Hn & Hup & Inv' & Hlive & H100 & Hfit & Hone & HlenA & HcapA & HfrA).
  destruct Hto as (fuel & tra & oa & sa & rest' & Ra & Tm & Out & Sa & EA & EgA & Fr).
  assert (He' : exec_s uo bo (tab (module_trees wasm)) Env 1 (e :: path) al (Env (e :: path)) fuel
                  (mkC (floc 1 [n]) [] mem1 glo1 0%nat) tra oa).
  { cbn [exec_s]. exists ta. split; [exact Ta |]. split; [exact Ra |].
    split; [intros q y _ _; apply agree_refl |].
    intros q x np nr y Hc0 Hy. exfalso. exact (Tm q x np nr y Hc0 Hy). }
  destruct (exec_s_mfun uo bo (tab (module_trees wasm)) tbl Env Tgt 1 (e :: path) al (Env (e :: path)) fuel _
              tra oa sa He' Out) as (Fu & HF).
  pose proof (ends_same uo bo wasm tbl Env Tgt al (floc 1 [n]) mem1 glo1 s' (e :: path) 0%nat _ Fu tra oa sa
                He HF (outst_end oa sa Out)) as E.
  subst sa. rewrite Sa in Est. injection Est as Er _. subst r'.
  exists c. split; [exact Hc' |]. split; [exact Hn |]. split; [exact Hlive |]. split; [exact H100 |].
  rewrite EA. split; [exact HcapA | exact HfrA].
Qed.

(* A CALL OF THE ALLOCATOR is a step of the chain (`CFAlloc`), and what it
   answers is a live object of the list after, of the size asked or more;
   every object of before keeps its capacity word. *)
Lemma owned_alloc : forall pre q y n rest sf r rest' path,
  owned pre (mg_of y) -> cstk y = n :: rest ->
  ends uo bo wasm tbl Env Tgt al (floc 1 [n]) (cmem y) (cglo y) sf (cev y :: path) 0%nat ->
  cstk sf = r :: rest' -> al_ok uo Env gl path (cev y) (cmem y) (cglo y) n ->
  oval Or (cev y) 0%nat = r ->
  owned (pre ++ [(q, y)]) (cmem sf, cglo sf).
Proof.
  intros pre q y n rest sf r rest' path (os1 & Hc & Hall & Hkeep) Ey He Esf Hal Er.
  unfold mg_of in Hc, Hall. cbn [fst snd] in Hc, Hall.
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & _ & _ & Hos).
  destruct (alloc_left L1 F1 (cmem y) (cglo y) path (cev y) n sf r rest' Inv He Esf Hal)
    as (c & Hc13 & Hn & Hoff & H100 & Hcap & Hfr).
  exists (OBytes r (bytes_at (cmem sf) r (Z.to_nat (u32 n))) :: os1). cbn [fst snd].
  split; [eapply CFAlloc; [exact Hc | exact Hsh | exact He | exact Esf | exact Hal] |].
  split.
  2:{ intros o0 Ho0 Hv0. destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp').
      exists o'. split; [right; exact Ho' |]. split; [exact Hv' | exact Hp']. }
  intros q' np y' n0 rest0 Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  - destruct (Hall q' np y' n0 rest0 Hcl Hin Est) as (o & Ho & Hv & Hp & Hw).
    exists o. split; [right; exact Ho |]. split; [exact Hv |]. split; [exact Hp |].
    destruct (obj_blk B L1 (cmem y) o (Hos o Ho) Hv) as (co & Lo).
    pose proof Inv as (HB0 & _ & _ & Hib & _).
    destruct (Hib _ (or_introl Lo)) as (Hco & Bo & _). cbn [fst snd] in Hco, Bo.
    pose proof (Hoff _ Lo) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    pose proof (bsz_range co Hco) as Rco. pose proof (bsz_range c Hc13) as Rc.
    rewrite (word_ext (cmem sf) (cmem y) (u32 (optr o) + 8)); [exact Hw |].
    intros x Hx. apply Hfr; lia.
  - injection E as _ <-. rewrite Ey in Est. injection Est as <- _.
    exists (OBytes r (bytes_at (cmem sf) r (Z.to_nat (u32 n)))). split; [left; reflexivity |].
    split; [reflexivity |]. cbn [optr]. split; [rewrite Er; reflexivity |].
    rewrite Hcap. lia.
Qed.

(* A STORE WITHIN THE BYTES ASKED OF AN EARLIER CALL of the allocator, past
   the header of what it answered, is a step of the chain
   (GuardPartLeafSteps.v's `write_step`); the object written in is after a
   live block, and every object keeps its capacity word. *)
Lemma owned_store : forall pre q y s' op ofs w v a rest n0 q0 np0 y0 rest0,
  owned pre (mg_of y) -> In q (ncalls tf) ->
  pstep1 uo bo (QStore op ofs) y = Some s' -> width op = Some w -> cstk y = v :: a :: rest ->
  12 <= ofs -> 0 <= n0 < 2147483648 -> ofs + w <= 12 + n0 ->
  In (q0, al, np0, 1%nat) (calls tf) -> In (q0, y0) pre -> cstk y0 = n0 :: rest0 -> a = oval Or (cev y0) 0%nat ->
  owned (pre ++ [(q, y)]) (mg_of s').
Proof.
  intros pre q y s' op ofs w v a rest n0 q0 np0 y0 rest0 (os1 & Hc & Hall & Hkeep) Hq Hp Ew Ey H12 Hn0 Hfit Hcl0 Hin0 Ey0
         Ea.
  unfold mg_of in Hc, Hall. cbn [fst snd] in Hc, Hall.
  destruct (Hall q0 np0 y0 n0 rest0 Hcl0 Hin0 Ey0) as (o & Ho & Hv & Hpo & Hwo).
  assert (Un : u32 n0 = n0) by (apply u32_id; unfold M32; lia).
  assert (Epo : u32 a = u32 (optr o)) by (rewrite Ea; symmetry; exact Hpo).
  assert (Hw : wrange (QStore op ofs) (cstk y) = Some (u32 a + ofs, w)).
  { cbn [wrange]. rewrite Ey, Ew. reflexivity. }
  pose proof (write_step wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L0 F0 W0 os1 (QStore op ofs) y s' o
                (u32 a + ofs) w Hc Hp Hw Ho Hv) as Kstep.
  assert (K1 : u32 (optr o) + 12 <= u32 a + ofs) by lia.
  assert (K2 : u32 a + ofs + w <= u32 (optr o) + 12 + word (cmem y) (u32 (optr o) + 8)) by lia.
  specialize (Kstep K1 K2).
  destruct (write_facts wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L0 F0 W0 os1 (QStore op ofs) y s' o
              (u32 a + ofs) w Hc Hp Hw Ho Hv) as (_ & _ & Hout & _).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & _ & _ & Hos).
  exists (OBlk (optr o) :: others (optr o) os1). unfold mg_of. cbn [fst snd].
  split; [exact Kstep |].
  split.
  2:{ intros o0 Ho0 Hv0. destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp').
      destruct (Z.eq_dec (u32 (optr o')) (u32 (optr o))) as [Eq | Ne].
      - exists (OBlk (optr o)). split; [left; reflexivity |]. split; [reflexivity |]. cbn [optr].
        rewrite <- Eq. exact Hp'.
      - exists o'. split; [| split; [exact Hv' | exact Hp']].
        right. unfold others. apply filter_In. split; [exact Ho' |]. apply negb_true_iff. apply Z.eqb_neq. exact Ne. }
  intros q' np y' n1 rest1 Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  2:{ injection E as <- _. exfalso. exact (ncalls_apart tf NDf q al np 1%nat Hq Hcl). }
  destruct (Hall q' np y' n1 rest1 Hcl Hin Est) as (o1 & Ho1 & Hv1 & Hp1 & Hw1).
  assert (Hsame : word (cmem s') (u32 (optr o1) + 8) = word (cmem y) (u32 (optr o1) + 8)).
  { apply word_ext. intros x Hx. apply Hout.
    destruct (obj_blk B L1 (cmem y) o (Hos o Ho) Hv) as (co & Lo).
    destruct (obj_blk B L1 (cmem y) o1 (Hos o1 Ho1) Hv1) as (c1 & L1o).
    pose proof Inv as (_ & _ & _ & Hib & Hdis & _ & _ & Hcapw).
    destruct (Hib _ (or_introl Lo)) as (Hco & _). destruct (Hib _ (or_introl L1o)) as (Hc1 & _).
    cbn [fst snd] in Hco, Hc1.
    pose proof (bsz_range co Hco) as Rco. pose proof (bsz_range c1 Hc1) as Rc1.
    pose proof (Hcapw _ Lo) as Ecap. cbn [fst snd] in Ecap.
    destruct (Hdis _ _ (or_introl Lo) (or_introl L1o)) as [Eb | Ob].
    - injection Eb as E1 E2. lia.
    - unfold off, bend in Ob. cbn [fst snd] in Ob. lia. }
  destruct (Z.eq_dec (u32 (optr o1)) (u32 (optr o))) as [Eq | Ne].
  - exists (OBlk (optr o)). split; [left; reflexivity |]. split; [reflexivity |]. cbn [optr].
    split; [rewrite <- Eq; exact Hp1 |]. rewrite <- Eq, Hsame. exact Hw1.
  - exists o1. split.
    + right. unfold others. apply filter_In. split; [exact Ho1 |]. apply negb_true_iff. apply Z.eqb_neq. exact Ne.
    + split; [exact Hv1 |]. split; [exact Hp1 |]. rewrite Hsame. exact Hw1.
Qed.

End Own.

(* THE THEOREM. A function `f` of a module the kernel accepted the fifth
   rule's statement for (`module_prov`, `(f, n, want)` one of its entries),
   whose tree is `own_only`: it asks no `memory.grow`; every call in it is of
   the allocator; every writing instruction in it is a store, twelve bytes or
   more past an address the statement lists with sources that are all calls
   of the allocator with a constant size, and ending within that size.

   THE MODULE'S OWN EXECUTION OF `f`, entered at a state of the chain (from a
   memory, globals and objects of the heap's invariant) and ended in a state,
   under the allocator's premises at each of its calls, ENDS AT A STATE OF
   THE CHAIN: every call was a `CFAlloc`, every store a step of
   GuardPartLeafSteps.v's `write_step`. AND NOTHING IS GIVEN UP: every live
   object of the list it was entered with is, at its pointer, a live object
   of the list it ends with. AND WHAT IT ALLOCATED IS THERE: what the
   allocator's own execution answered at each call of it by this tree (the
   top of the stack it ended with) is the pointer of a live object of the
   list at the end, whose capacity word is the size asked or more -- the form
   a caller's step can use.

   NOT SAID. Anything of a function that calls anything else, sets a global,
   copies, fills, or stores into what it was handed (a parameter) or into a
   block's header; the allocator's premises (`al_ok`: the size asked has a
   class, and where the class's free list is empty the frontier does not
   wrap and there is room, or the environment's `memory.grow` gives it) are
   taken at each call, as `CFAlloc` takes them; that the execution ends
   (one that traps or runs out of fuel is not spoken of); what the objects of
   the list hold after (an object written in is after a live block of which
   nothing more is said); which of the blocks it allocated the function
   hands back. *)
Theorem own_fun_chain : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall f n want, In (f, n, want) asks ->
  forall ta gl tf,
    tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
    alloc_shape (module_trees wasm) al = true ->
    tab (module_trees wasm) f = Some tf -> own_only al ta tf want = true ->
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
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf Ta Hgl Hsh Tf Hown uo bo tbl Env Tgt Hclz B mem glo os L F W
         d fuel path s tr o sf os1 Hc Em Hsf Hroom.
  (* the class *)
  unfold own_only in Hown. apply andb_prop in Hown. destruct Hown as [Hown Hta].
  apply andb_prop in Hown. destruct Hown as [Hown Hcalls]. apply andb_prop in Hown. destruct Hown as [Hgrow Hstores].
  apply negb_true_iff in Hgrow. rewrite lone_grow_is in Hgrow.
  rewrite forallb_forall in Hstores. rewrite forallb_forall in Hcalls.
  rewrite forallb_forall in Hta.
  (* the fifth rule's statement, of this function *)
  pose proof (proj2 (proj2 (module_prov_upto wasm al K hp Sm asks Hm))) as Hall.
  destruct (Hall f n want Hin) as [_ [tree [Ht Hw]]].
  pose proof (module_trees_sound wasm f tf (tab_in (module_trees wasm) f tf Tf)) as Ht'.
  rewrite Ht in Ht'. injection Ht' as Etree. subst tree.
  pose proof (module_trees_nodup wasm f tf Tf) as NDf.
  destruct (alloc_shape_at wasm al Hsh) as (H0al & _).
  (* the table of answers under which the reference run is this execution *)
  cbn [mfun] in Em. rewrite Tf in Em. injection Em as Em.
  match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
  destruct (sim uo bo (Env path) Hd fuel tf s tr o sf NDf Em Hsf (Env path)) as (Or & _ & Lr & C).
  pose proof (Lr Or (fun k _ => agree_refl Or k)) as Rr.
  (* every call of the tree: of the allocator, answered by its own execution *)
  assert (Hcall : forall q x np nr y, In (q, x, np, nr) (calls tf) -> In (q, y) tr ->
            x = al /\ np = 1%nat /\ nr = 1%nat /\ (1 <= length (cstk y))%nat
            /\ exists tr' o' sf',
                 mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) al
                      (GuardPartModExec.frame 1 y) = Some (tr', o')
                 /\ end_state o' = Some sf' /\ (1 <= length (cstk sf'))%nat
                 /\ omem Or (cev y) = cmem sf' /\ oglo Or (cev y) = cglo sf'
                 /\ oval Or (cev y) = (fun k => nth k (cstk sf') 0)).
  { intros q x np nr y Hq Hy.
    pose proof (Hcalls _ Hq) as Hk. cbn [fst snd] in Hk.
    apply andb_prop in Hk. destruct Hk as [Hk Enr]. apply andb_prop in Hk. destruct Hk as [Ex Enp].
    apply Z.eqb_eq in Ex. apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr. subst x np nr.
    destruct (C q al 1%nat 1%nat y Hy Hq) as (Hnp & a & Ha & (B1 & B2 & B3) & _).
    split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |]. split; [exact Hnp |].
    unfold Hd in Ha. cbv beta iota in Ha.
    assert (E0 : (0 <=? al) = true) by (apply Z.leb_le; exact H0al).
    rewrite E0, Ta in Ha. unfold hand in Ha.
    destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) al (GuardPartModExec.frame 1 y))
      as [[tr' o']|] eqn:Ef; [| discriminate Ha].
    destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
    destruct (1 <=? length (cstk sf'))%nat eqn:E1; [| discriminate Ha]. injection Ha as <-.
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
    destruct (Hcall q c np nr y Hq Hy') as (Ec & Enp & Enr & Hnp & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
    subst c np nr.
    split; [exact Hnp |]. left. split; [exact H0al |].
    destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel (cev y :: path) al
                (GuardPartModExec.frame 1 y) tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
    exists O', fuel, (GuardPartModExec.frame 1 y), tr', o', sf'.
    split; [exact He' |]. split; [| split; [exact (end_outst _ _ Ee) |]].
    - unfold entered, GuardPartModExec.frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
      intros i Hi. unfold floc.
      replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat 1)) with true
        by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
      rewrite Nat2Z.id. reflexivity.
    - unfold handed_back. split; [exact B1 |]. split; [exact B2 |].
      intros _. rewrite B3. destruct (cstk sf') as [|v0 rest0]; [cbn [length] in Hlen; lia |].
      exists rest0. reflexivity. }
  assert (Hprov : forall p k l t1 x t2 v, In (Z.of_nat p, k, l) want -> tr = t1 ++ (p, x) :: t2 ->
            nth_error (cstk x) k = Some v ->
            from (cloc s) (alloc_before uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x)
                 (alloc_before_sz uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x) l v).
  { intros p k l t1 x t2 v Hl Etr Hv. destruct (Hw p k l Hl) as (_ & Hfrom).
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
    - (* a writing instruction: a store into what the allocator answered before *)
      intros t1 q i y t2 s' Et Hqi Hwq Hp Hj. cbn [app] in Hj |- *.
      destruct (own_store_writes want q i (Hstores _ Hqi) Hwq) as (op & ofs & w & l & Ei & Ew & H12 & Hl & Hsz).
      subst i.
      assert (Ey : exists v a rest, cstk y = v :: a :: rest).
      { cbn [pstep1] in Hp. destruct (cstk y) as [|v st]; cbv beta iota in Hp; try discriminate Hp.
        destruct st as [|a rest]; cbv beta iota in Hp; try discriminate Hp. exists v, a, rest. reflexivity. }
      destruct Ey as (v & a & rest & Ey).
      assert (Hv : nth_error (cstk y) 1 = Some a) by (rewrite Ey; reflexivity).
      destruct (Hprov q 1%nat l t1 y t2 a Hl Et Hv) as (r & Hr & Hsrc).
      destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
      destruct Hsrc as [Hsrc | Hsrc].
      + destruct Hsrc as (q0 & np0 & y0 & rest0 & Hq0 & Hy0 & _ & Ea & Ey0).
        exact (owned_store wasm al gl ta tf Ta Hgl NDf uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 t1 q y s' op ofs w
                 v a rest n0 q0 np0 y0 rest0 Hj (plains_ncalls tf q _ Hqi) Hp Ew Ey H12 Hn0 Hfit Hq0 Hy0 Ey0 Ea).
      + (* nothing a call inside the allocator's run left: its tree holds no call that leaves one result *)
        exfalso.
        destruct Hsrc as (q0 & c & np0 & y0 & O' & fuel' & s'' & tr' & o' & sf0 & Hq0 & _ & _ & _ & _ & _ & _ & Hai).
        pose proof (Hcalls _ Hq0) as Hk. cbn [fst snd] in Hk.
        apply andb_prop in Hk. destruct Hk as [Hk _]. apply andb_prop in Hk. destruct Hk as [Ex _].
        apply Z.eqb_eq in Ex. subst c.
        destruct d as [|d']; [exact Hai |]. cbn [alloc_in_sz] in Hai.
        destruct Hai as (tree0 & Ht0 & Hx). rewrite Ta in Ht0. injection Ht0 as Et0. subst tree0.
        destruct Hx as [Hx | Hx].
        * destruct Hx as (q1 & np1 & y1 & rest1 & Hq1 & _).
          pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
        * destruct Hx as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
          pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
    - (* a call: of the allocator *)
      intros t1 q x np nr y t2 Et Hq Hnp Hj. cbn [app] in Hj |- *.
      assert (Hy : In (q, y) tr) by (rewrite Et; apply in_or_app; right; left; reflexivity).
      destruct (Hcall q x np nr y Hq Hy) as (Ex & Enp & Enr & _ & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
      subst x np nr.
      destruct (cstk y) as [|n00 rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
      destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
      rewrite B1, B2.
      apply (owned_alloc wasm al gl ta tf Ta Hgl Hsh uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 t1 q y n00 rest00 sf'
               r rest' path Hj Ey).
      + exists d, fuel, tr', o'. split; [| exact Ee].
        unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef.
      + exact Esf.
      + exact (Hroom q 1%nat y n00 rest00 Hq Hy Ey).
      + rewrite B3. reflexivity. }
  destruct (walk uo bo Or J fuel tf s tr o [] Rr Hgrow J0 Hst sf Hsf) as (os2 & Hc2 & Hall2 & Hkeep).
  exists os2. split; [exact Hc2 |]. split; [exact Hkeep |].
  (* what the allocator answered at a call of this tree: a live object of the list at the end *)
  intros q np y n0 rest tr' o' sf' r rest' Hq Hy Ey Ef Ee Esf.
  destruct (Hall2 q np y n0 rest Hq Hy Ey) as (o1 & Ho1 & Hv1 & Hp1 & Hw1).
  exists o1. split; [exact Ho1 |]. split; [exact Hv1 |]. split; [| exact Hw1].
  rewrite Hp1.
  destruct (Hcall q al np 1%nat y Hq Hy) as (_ & Enp & _ & _ & tr'' & o'' & sf'' & Ef' & Ee' & _ & _ & _ & B3).
  subst np. rewrite Ef in Ef'. injection Ef' as <- <-. rewrite Ee in Ee'. injection Ee' as <-.
  rewrite B3, Esf. reflexivity.
Qed.

Print Assumptions ncalls_apart.
Print Assumptions walk.
Print Assumptions lone_plain_is.
Print Assumptions lone_grow_is.
Print Assumptions own_store_writes.
Print Assumptions alloc_left.
Print Assumptions owned_alloc.
Print Assumptions owned_store.
Print Assumptions own_fun_chain.
