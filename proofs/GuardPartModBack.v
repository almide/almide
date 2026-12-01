(* Almide trust spine — an execution that follows its calls and enters every
   function in its frame IS the module's own execution.

   GuardPartModExec.v shows one way: the module's own execution (`mfun`: a
   call RUNS the function called from `frame` -- its operands, zeros, an
   empty stack), when it ends in a state, is an execution that follows its
   calls (`exec_r`). Here the other way, for the executions that could be
   the module's own:

     exec_s d path f Or fuel s tr o
                 `exec_r` with every function called entered in `frame`,
                 every call a call of a function of the module that takes
                 back at most one value and gets it from the top of the
                 stack its callee ended with, and every `memory.size` or
                 `memory.grow` it comes to answered as the environment
                 answers it (`path`: the calls it was reached through).
     exec_s_exec_r
                 such an execution is an `exec_r`.
     back        a reference run whose calls a handler answers as the
                 table of answers does, and whose `memory.size` and
                 `memory.grow` the environment answers so, is the run
                 `mrun` makes with that handler and that environment.
     exec_s_mfun such an execution that ends in a state: with fuel enough,
                 `mfun` ends with the same trace in the same state. THE
                 MODULE'S OWN EXECUTION ENDS THERE.

   NOT SAID: calls through the table and imports (an `exec_s` comes to
   none). The reference run is this development's own definition. (That the
   executions the existence theorems exhibit are `exec_s` is shown since:
   GuardPartStrictNew.v and the other GuardPartStrict files.) *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardPartEval GuardPartFuel GuardPartModExec.
Import ListNotations.
Open Scope Z_scope.

(* Where a tree has a `memory.size` or a `memory.grow`. *)
Fixpoint oposs1 (n : node) : list nat :=
  match n with
  | NBlock _ _ body | NLoop _ _ body => flat_map oposs1 body
  | NIf _ _ _ thn els => flat_map oposs1 thn ++ flat_map oposs1 els
  | NOther p _ _ _ => [p]
  | _ => []
  end.

Definition oposs (ns : list node) : list nat := flat_map oposs1 ns.

Lemma outst_end : forall o s, outst o s -> end_state o = Some s.
Proof.
  intros o s Hs. destruct o; cbn [outst] in Hs; try contradiction; subst; reflexivity.
Qed.

(* One bound for finitely many. *)
Lemma bound_all : forall (A : Type) (l : list A) (P : A -> nat -> Prop),
  (forall a, In a l -> exists F, forall n, (F <= n)%nat -> P a n) ->
  exists F, forall a, In a l -> forall n, (F <= n)%nat -> P a n.
Proof.
  induction l as [|a l IH]; intros P Hl; [exists 0%nat; intros a [] |].
  destruct (Hl a (or_introl eq_refl)) as (F1 & H1).
  destruct (IH P (fun b Hb => Hl b (or_intror Hb))) as (F2 & H2).
  exists (F1 + F2)%nat. intros b [<- | Hb] n Hn; [apply H1; lia | apply (H2 b Hb); lia].
Qed.

Section Back.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable E : orc.
Variable H : node -> cst -> option ans.
Variable O : orc.

(* Every call the trace comes to (with its operands) the handler answers as
   `O` does; every `memory.size` or `memory.grow` it comes to, the
   environment answers as `O` does. *)
Definition answered (cs : list (nat * Z * nat * nat)) (os : list nat) (tr : trace) : Prop :=
  (forall q x np nr y, In (q, x, np, nr) cs -> In (q, y) tr -> (np <= length (cstk y))%nat ->
     exists a, H (NCall q x np nr) y = Some a
               /\ omem O (cev y) = fst (fst a) /\ oglo O (cev y) = snd (fst a)
               /\ map (oval O (cev y)) (seq 0 nr) = map (snd a) (seq 0 nr))
  /\ (forall q y, In (q, y) tr -> In q os -> agree_at O E (cev y)).

Lemma answered_sub : forall cs os tr cs' os' tr',
  (forall c, In c cs' -> In c cs) -> (forall q, In q os' -> In q os) -> (forall e, In e tr' -> In e tr) ->
  answered cs os tr -> answered cs' os' tr'.
Proof.
  intros cs os tr cs' os' tr' Hc Ho Ht [A B]. split.
  - intros q x np nr y Hin Hy Hnp. exact (A q x np nr y (Hc _ Hin) (Ht _ Hy) Hnp).
  - intros q y Hy Hq. exact (B q y (Ht _ Hy) (Ho _ Hq)).
Qed.

Definition back_list (f : nat) : Prop :=
  forall ns s tr o, run uo bo O f ns s = (tr, o) -> answered (calls ns) (oposs ns) tr ->
  mrun uo bo E H f ns s = (tr, o).

Definition back_node (f : nat) : Prop :=
  forall n s tr o, node_run uo bo O (run uo bo O f) n s = (tr, o) -> answered (calls1 n) (oposs1 n) tr ->
  mnode uo bo E H (mrun uo bo E H f) n s = (tr, o).

Ltac sub An := refine (answered_sub _ _ _ _ _ _ _ _ _ An); [intros c0 Hc0 | intros q0 Hq0 | intros e0 He0].

Lemma back_node_step : forall f, back_list f -> back_node f.
Proof.
  intros f IH n s tr o E0 An.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d0
                 | pos | pos | pos x np nr | pos np nr wm];
    try (cbn [mnode node_run] in *; exact E0).
  - (* a block *)
    cbn [node_run] in E0. destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb. injection E0 as <- <-.
    cbn [mnode node_run]. rewrite (IH body _ t ob Eb); [reflexivity |].
    sub An; [exact Hc0 | exact Hq0 | right; exact He0].
  - (* a loop *)
    cbn [node_run] in E0. destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb.
    assert (Ab : forall t', (forall e, In e t' -> In e tr) -> answered (calls body) (oposs body) t').
    { intros t' Ht'. sub An; [exact Hc0 | exact Hq0 | exact (Ht' e0 He0)]. }
    destruct ob as [sb | l sb | sb | |];
      try (injection E0 as <- <-; cbn [mnode node_run];
           rewrite (IH body _ t _ Eb (Ab t (fun e He => or_intror He))); reflexivity).
    destruct l as [|l];
      [| injection E0 as <- <-; cbn [mnode node_run];
         rewrite (IH body _ t _ Eb (Ab t (fun e He => or_intror He))); reflexivity].
    destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:El. injection E0 as <- <-.
    cbn [mnode node_run].
    rewrite (IH body _ t _ Eb (Ab t (fun e He => or_intror (in_or_app _ _ _ (or_introl He))))).
    cbv beta iota.
    rewrite (IH [NLoop pos res body] _ t' o' El); [reflexivity |].
    sub An.
    + unfold calls in Hc0. cbn [flat_map calls1] in Hc0. rewrite app_nil_r in Hc0. exact Hc0.
    + unfold oposs in Hq0. cbn [flat_map oposs1] in Hq0. rewrite app_nil_r in Hq0. exact Hq0.
    + right. apply in_or_app. right. exact He0.
  - (* an if *)
    cbn [node_run] in E0. destruct (cstk s) as [|c st] eqn:Es.
    { cbn [mnode node_run]. rewrite Es. exact E0. }
    destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t ob] eqn:Eb.
    injection E0 as <- <-.
    cbn [mnode node_run]. rewrite Es. rewrite (IH _ _ t ob Eb); [reflexivity |].
    cbn [calls1 oposs1] in An. destruct (u32 c =? 0).
    + sub An; [apply in_or_app; right; exact Hc0 | apply in_or_app; right; exact Hq0 | right; exact He0].
    + sub An; [apply in_or_app; left; exact Hc0 | apply in_or_app; left; exact Hq0 | right; exact He0].
  - (* a call *)
    cbn [node_run] in E0. injection E0 as <- <-. cbn [mnode].
    destruct (np <=? length (cstk s))%nat eqn:Enp.
    + destruct An as [A _].
      destruct (A pos x np nr s ltac:(cbn [calls1]; left; reflexivity) ltac:(left; reflexivity)
                  ltac:(apply Nat.leb_le; exact Enp)) as (a & Ha & E1 & E2 & E3).
      rewrite Ha. cbn [node_run]. rewrite Enp. unfold results, const_orc. cbn [omem oglo oval].
      rewrite E1, E2, E3. reflexivity.
    + destruct (H (NCall pos x np nr) s) as [a|]; [| reflexivity].
      cbn [node_run]. rewrite Enp. reflexivity.
  - (* memory.size, memory.grow: the environment's answer *)
    cbn [mnode]. destruct An as [_ B].
    assert (Ag : agree_at O E (cev s)).
    { apply (B pos s); [| cbn [oposs1]; left; reflexivity].
      pose proof E0 as E0'. cbn [node_run] in E0'. injection E0' as Et _. rewrite <- Et. left. reflexivity. }
    rewrite <- (ask_agree uo bo O E (run uo bo O f) (mrun uo bo E H f) (NOther pos np nr wm) s I Ag). exact E0.
Qed.

Theorem back : forall f, back_list f.
Proof.
  induction f as [|f IH]; intros ns s tr o E0 An; cbn [run] in E0; cbn [mrun].
  - exact E0.
  - destruct ns as [|n r]; [exact E0 |].
    destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
    unfold calls, oposs in An. cbn [flat_map] in An.
    assert (A1 : forall t', (forall e, In e t' -> In e tr) -> answered (calls1 n) (oposs1 n) t').
    { intros t' Ht'. sub An; [apply in_or_app; left; exact Hc0 | apply in_or_app; left; exact Hq0 | exact (Ht' e0 He0)]. }
    assert (A2 : forall t', (forall e, In e t' -> In e tr) -> answered (calls r) (oposs r) t').
    { intros t' Ht'. sub An; [apply in_or_app; right; exact Hc0 | apply in_or_app; right; exact Hq0 | exact (Ht' e0 He0)]. }
    destruct o1 as [s1 | l s1 | s1 | |].
    { destruct (run uo bo O f r s1) as [t2 o2] eqn:E2. injection E0 as <- <-.
      rewrite (back_node_step f IH n s t1 _ E1 (A1 t1 (fun e He => in_or_app _ _ _ (or_introl He)))).
      rewrite (IH r s1 t2 o2 E2 (A2 t2 (fun e He => in_or_app _ _ _ (or_intror He)))).
      reflexivity. }
    { injection E0 as <- <-. rewrite (back_node_step f IH n s t1 _ E1 (A1 t1 (fun e He => He))). reflexivity. }
    { injection E0 as <- <-. rewrite (back_node_step f IH n s t1 _ E1 (A1 t1 (fun e He => He))). reflexivity. }
    { injection E0 as <- <-. rewrite (back_node_step f IH n s t1 _ E1 (A1 t1 (fun e He => He))). reflexivity. }
    { injection E0 as <- <-. rewrite (back_node_step f IH n s t1 _ E1 (A1 t1 (fun e He => He))). reflexivity. }
Qed.

End Back.

Print Assumptions back.

(* ══ ENTERED IN ITS FRAME ══════════════════════════════════════════════ *)

Section Strict.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* The environment: what `memory.size` and `memory.grow` answer in the
   execution of the function reached through the calls numbered `path`. *)
Variable Env : list nat -> orc.

Fixpoint exec_s (d : nat) (path : list nat) (f : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome)
  : Prop :=
  match d with
  | 0%nat => False
  | S d' =>
      exists tree,
        trees f = Some tree
        /\ run uo bo Or fuel tree s = (tr, o)
        /\ (forall q y, In (q, y) tr -> In q (oposs tree) -> agree_at Or (Env path) (cev y))
        /\ forall q x np nr y, In (q, x, np, nr) (calls tree) -> In (q, y) tr ->
             (np <= length (cstk y))%nat /\ (nr <= 1)%nat /\ 0 <= x
             /\ exists O' fuel' tr' o' sf,
                  exec_s d' (cev y :: path) x O' fuel' (frame np y) tr' o'
                  /\ outst o' sf /\ (nr <= length (cstk sf))%nat
                  /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf
                  /\ (nr = 1%nat -> oval Or (cev y) 0%nat = nth 0 (cstk sf) 0)
  end.

Lemma exec_s_tree : forall d path f Or fuel s tr o, exec_s d path f Or fuel s tr o -> exists t, trees f = Some t.
Proof.
  intros d path f Or fuel s tr o He. destruct d as [|d]; [destruct He |].
  cbn [exec_s] in He. destruct He as (tree & Et & _). exists tree. exact Et.
Qed.

Theorem exec_s_exec_r : forall d path f Or fuel s tr o,
  exec_s d path f Or fuel s tr o -> exec_r uo bo trees tbl d f Or fuel s tr o.
Proof.
  induction d as [|d IH]; intros path f Or fuel s tr o He; [destruct He |].
  cbn [exec_s] in He. destruct He as (tree & Et & Hrun & _ & Hcalls).
  cbn [exec_r]. exists tree. split; [exact Et |]. split; [exact Hrun |].
  intros q x np nr y Hc Hy.
  destruct (Hcalls q x np nr y Hc Hy) as (Hnp & _ & Hx & O' & fuel' & tr' & o' & sf & He' & Ho' & Hlen & Om & Og & Ov).
  split; [exact Hnp |]. left. split; [exact Hx |].
  exists O', fuel', (frame np y), tr', o', sf.
  split; [exact (IH _ _ _ _ _ _ _ He') |]. split; [| split; [exact Ho' |]].
  - unfold entered, frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
    intros i Hi. unfold floc.
    replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
      by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
    rewrite Nat2Z.id. reflexivity.
  - unfold handed_back. split; [exact Om |]. split; [exact Og |].
    intros E1. specialize (Ov E1). subst nr.
    destruct (cstk sf) as [|v rest]; [cbn [length] in Hlen; lia |]. exists rest. rewrite Ov. reflexivity.
Qed.

Variable Tgt : list nat -> nat -> Z.

Theorem exec_s_mfun : forall d path f Or fuel s tr o sf,
  exec_s d path f Or fuel s tr o -> outst o sf ->
  exists F, forall fuel2, (F <= fuel2)%nat ->
    mfun uo bo trees tbl Env Tgt d fuel2 path f s = Some (tr, o).
Proof.
  induction d as [|d IH]; intros path f Or fuel s tr o sf He Hsf; [destruct He |].
  cbn [exec_s] in He. destruct He as (tree & Et & Hrun & Hno & Hcalls).
  (* one bound for the calls the trace comes to *)
  set (P := fun (p : (nat * Z * nat * nat) * (nat * cst)) (n : nat) =>
              let '((q, x, np, nr), (q', y)) := p in
              q = q' ->
              (nr <= 1)%nat /\ 0 <= x /\ (exists tx, trees x = Some tx)
              /\ exists tr' o' sf',
                   mfun uo bo trees tbl Env Tgt d n (cev y :: path) x (frame np y) = Some (tr', o')
                   /\ outst o' sf' /\ (nr <= length (cstk sf'))%nat
                   /\ omem Or (cev y) = cmem sf' /\ oglo Or (cev y) = cglo sf'
                   /\ (nr = 1%nat -> oval Or (cev y) 0%nat = nth 0 (cstk sf') 0)).
  destruct (bound_all _ (list_prod (calls tree) tr) P) as (F & HF).
  { intros [[[[q x] np] nr] [q' y]] Hin. apply in_prod_iff in Hin. destruct Hin as [Hc Hy]. unfold P.
    destruct (Nat.eq_dec q q') as [<- | Nq]; [| exists 0%nat; intros n _ Eq; contradiction].
    destruct (Hcalls q x np nr y Hc Hy)
      as (_ & Hnr & Hx & O' & fuel' & tr' & o' & sf' & He' & Ho' & Hlen & Om & Og & Ov).
    destruct (IH (cev y :: path) x O' fuel' (frame np y) tr' o' sf' He' Ho') as (F1 & HF1).
    destruct (exec_s_tree _ _ _ _ _ _ _ _ He') as (tx & Etx).
    exists F1. intros n Hn _. split; [exact Hnr |]. split; [exact Hx |]. split; [exists tx; exact Etx |].
    exists tr', o', sf'. split; [exact (HF1 n Hn) |]. split; [exact Ho' |]. split; [exact Hlen |].
    split; [exact Om |]. split; [exact Og | exact Ov]. }
  exists (F + fuel)%nat. intros fuel2 Hf2.
  cbn [mfun]. rewrite Et. f_equal.
  assert (Ho : o <> OFuel) by (intros ->; exact Hsf).
  pose proof (run_mono uo bo Or fuel tree s tr o Hrun Ho (fuel2 - fuel)) as R2.
  replace (fuel + (fuel2 - fuel))%nat with fuel2 in R2 by lia.
  apply (back uo bo (Env path) _ Or fuel2 tree s tr o R2).
  split; [| exact Hno].
  intros q x np nr y Hc Hy Hnp.
  pose proof (HF ((q, x, np, nr), (q, y)) (in_prod _ _ _ _ Hc Hy) fuel2 ltac:(lia)) as HP.
  unfold P in HP. specialize (HP eq_refl).
  destruct HP as (Hnr & Hx & (tx & Etx) & tr' & o' & sf' & Ef & Ho' & Hlen & Om & Og & Ov).
  exists (take_ans sf'). split.
  - replace (0 <=? x) with true by (symmetry; apply Z.leb_le; exact Hx).
    rewrite Etx, Ef. unfold hand. rewrite (outst_end _ _ Ho').
    replace (nr <=? length (cstk sf'))%nat with true by (symmetry; apply Nat.leb_le; exact Hlen).
    reflexivity.
  - unfold take_ans. cbn [fst snd]. split; [exact Om |]. split; [exact Og |].
    destruct nr as [|[|nr]]; [reflexivity | cbn [seq map]; rewrite (Ov eq_refl); reflexivity | lia].
Qed.

End Strict.

Print Assumptions exec_s_exec_r.
Print Assumptions exec_s_mfun.
