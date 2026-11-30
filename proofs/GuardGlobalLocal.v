(* Almide trust spine — a global the calls leave alone, read as a local.

   The rules that read one function forget every global at every call: the
   reference run answers a call with any globals at all. A function that
   reads a global into a local, calls functions that never assign that
   global, and then releases the local as "what the global holds" is refused
   by them, although at the release the global still holds that value.

     `tglob g L tree`  the tree with every `global.get g` read as
                       `local.get L` and every `global.set g` as
                       `local.set L`, each at its byte.

     `global_local_run`  when no instruction of `tree` names local `L`, a
                       run of `tree` in which every call left global `g` as
                       it found it goes, state by state, as the run of
                       `tglob g L tree` from the same state with `L` holding
                       what `g` held: the same instructions in the same
                       order, the same stack, memory and count of calls in
                       each state, every other local and every other global
                       the same, and local `L` of the one holding what
                       global `g` of the other holds (`rel`, `trel`, `orel`).

   What it does NOT say. `keeps` is a PREMISE about the run: the oracle's
   answer at each call of the tree leaves global `g` as the call found it.
   Nothing here says which functions may assign the global (GuardView.v
   lists them and has the kernel check the list against every body; that is
   a computation with no theorem about runs), nor ties the oracle's answer
   to a run of the function called. The reference run is this development's
   own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites.
Import ListNotations.
Open Scope Z_scope.

Section GlobalLocal.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The global, and the local it is read as. *)
Variable g : Z.
Variable L : Z.

Definition tg_plain (i : plain) : plain :=
  match i with
  | QGGet h => if h =? g then QGet L else i
  | QGSet h => if h =? g then QSet L else i
  | _ => i
  end.

Fixpoint tglob1 (n : node) : node :=
  match n with
  | NPlain p i => NPlain p (tg_plain i)
  | NBlock p res body => NBlock p res (map tglob1 body)
  | NLoop p res body => NLoop p res (map tglob1 body)
  | NIf p res he thn els => NIf p res he (map tglob1 thn) (map tglob1 els)
  | _ => n
  end.

Definition tglob (ns : list node) : list node := map tglob1 ns.

Lemma tglob1_block : forall p res body, tglob1 (NBlock p res body) = NBlock p res (tglob body).
Proof. reflexivity. Qed.

Lemma tglob1_loop : forall p res body, tglob1 (NLoop p res body) = NLoop p res (tglob body).
Proof. reflexivity. Qed.

Lemma tglob1_if : forall p res he thn els,
  tglob1 (NIf p res he thn els) = NIf p res he (tglob thn) (tglob els).
Proof. reflexivity. Qed.

Lemma tglob_cons : forall n r, tglob (n :: r) = tglob1 n :: tglob r.
Proof. reflexivity. Qed.

Lemma tglob_loop_one : forall p res body, tglob [NLoop p res body] = [NLoop p res (tglob body)].
Proof. reflexivity. Qed.

(* The instruction names local `L`. *)
Definition uses (i : plain) : bool :=
  match i with
  | QGet x => x =? L
  | QSet x => x =? L
  | QTee x => x =? L
  | _ => false
  end.

Definition fresh (ns : list node) : bool :=
  forallb (fun e => negb (uses (snd e))) (plains ns).

(* The bytes of the calls. *)
Fixpoint cposs1 (n : node) : list nat :=
  match n with
  | NCall p _ _ _ => [p]
  | NBlock _ _ body => flat_map cposs1 body
  | NLoop _ _ body => flat_map cposs1 body
  | NIf _ _ _ thn els => flat_map cposs1 thn ++ flat_map cposs1 els
  | _ => []
  end.

Definition cposs (ns : list node) : list nat := flat_map cposs1 ns.

Lemma cposs_first : forall n r q, In q (cposs1 n) -> In q (cposs (n :: r)).
Proof. intros n r q H. unfold cposs. cbn [flat_map]. apply in_or_app. left. exact H. Qed.

Lemma cposs_rest : forall n r q, In q (cposs r) -> In q (cposs (n :: r)).
Proof. intros n r q H. unfold cposs in *. cbn [flat_map]. apply in_or_app. right. exact H. Qed.

Lemma cposs_one : forall n q, In q (cposs [n]) -> In q (cposs1 n).
Proof. intros n q H. unfold cposs in H. cbn [flat_map] in H. rewrite app_nil_r in H. exact H. Qed.

(* Every call of the run that stands at one of the bytes `cs` left global
   `g` as it found it. *)
Definition keeps (cs : list nat) (t : trace) : Prop :=
  forall q y, In q cs -> In (q, y) t -> oglo O (cev y) g = cglo y g.

(* The state of the run of the tree, and the state of the run of the
   rewritten tree. *)
Definition rel (s s' : cst) : Prop :=
  cstk s' = cstk s
  /\ cmem s' = cmem s
  /\ cev s' = cev s
  /\ (forall x, x <> L -> cloc s' x = cloc s x)
  /\ cloc s' L = cglo s g
  /\ (forall h, h <> g -> cglo s' h = cglo s h).

Definition orel (o o' : outcome) : Prop :=
  match o, o' with
  | ONext s, ONext s' => rel s s'
  | OBr l s, OBr l' s' => l = l' /\ rel s s'
  | ORet s, ORet s' => rel s s'
  | OTrap, OTrap => True
  | OFuel, OFuel => True
  | _, _ => False
  end.

Definition trel (t t' : trace) : Prop :=
  Forall2 (fun e e' => fst e = fst e' /\ rel (snd e) (snd e')) t t'.

Lemma rel_stk : forall s s' st, rel s s' -> rel (with_stk s st) (with_stk s' st).
Proof.
  intros s s' st (Hk & Hm & He & Hl & HL & Hg). unfold rel, with_stk. cbn [cstk cmem cev cloc cglo].
  repeat split; assumption.
Qed.

Lemma orel_leave : forall res outer o o', orel o o' -> orel (leave res outer o) (leave res outer o').
Proof.
  intros res outer o o' H.
  destruct o as [s1 | [|l] s1 | s1 | |]; destruct o' as [s1' | [|l'] s1' | s1' | |]; cbn [orel] in H;
    try contradiction; cbn [leave].
  - unfold leave_at. rewrite (proj1 H). destruct (_ <=? _)%nat; cbn [orel]; [exact (rel_stk _ _ _ H) | exact I].
  - destruct H as [_ H]. unfold leave_at. rewrite (proj1 H).
    destruct (_ <=? _)%nat; cbn [orel]; [exact (rel_stk _ _ _ H) | exact I].
  - destruct H as [H _]. discriminate H.
  - destruct H as [H _]. discriminate H.
  - destruct H as [H Hr]. injection H as <-. cbn [orel]. split; [reflexivity | exact Hr].
  - cbn [orel]. exact H.
  - exact I.
  - exact I.
Qed.

(* One instruction that is not control. *)
Lemma plain_gl : forall i s s',
  rel s s' -> uses i = false ->
  match pstep1 uo bo i s, pstep1 uo bo (tg_plain i) s' with
  | Some t, Some t' => rel t t'
  | None, None => True
  | _, _ => False
  end.
Proof.
  intros i s s' (Hk & Hm & He & Hl & HL & Hg) Hu.
  destruct i as [ | x | x | x | h | h | z | z | op | op | op off | op off | | | | ];
    cbn [uses] in Hu; cbn [tg_plain].
  - (* nop *) cbn [pstep1]. repeat split; assumption.
  - (* local.get *)
    apply Z.eqb_neq in Hu. cbn [pstep1]. unfold rel, with_stk. cbn [cstk cmem cev cloc cglo].
    rewrite Hk, (Hl x Hu). repeat split; assumption.
  - (* local.set *)
    apply Z.eqb_neq in Hu. cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|a r]; [exact I |].
    unfold rel. cbn [cstk cmem cev cloc cglo]. repeat split; try assumption.
    + intros y Hy. unfold upd_loc. destruct (x =? y); [reflexivity | exact (Hl y Hy)].
    + unfold upd_loc. apply Z.eqb_neq in Hu. rewrite Hu. exact HL.
  - (* local.tee *)
    apply Z.eqb_neq in Hu. cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|a r]; [exact I |].
    unfold rel. cbn [cstk cmem cev cloc cglo]. repeat split; try assumption.
    + intros y Hy. unfold upd_loc. destruct (x =? y); [reflexivity | exact (Hl y Hy)].
    + unfold upd_loc. apply Z.eqb_neq in Hu. rewrite Hu. exact HL.
  - (* global.get *)
    destruct (h =? g) eqn:Eh.
    + apply Z.eqb_eq in Eh. subst h. cbn [pstep1]. unfold rel, with_stk. cbn [cstk cmem cev cloc cglo].
      rewrite Hk, HL. repeat split; assumption.
    + apply Z.eqb_neq in Eh. cbn [pstep1]. unfold rel, with_stk. cbn [cstk cmem cev cloc cglo].
      rewrite Hk, (Hg h Eh). repeat split; assumption.
  - (* global.set *)
    destruct (h =? g) eqn:Eh.
    + apply Z.eqb_eq in Eh. subst h. cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|a r]; [exact I |].
      unfold rel. cbn [cstk cmem cev cloc cglo]. repeat split; try assumption.
      * intros y Hy. unfold upd_loc. assert (E : (L =? y) = false) by (apply Z.eqb_neq; congruence).
        rewrite E. exact (Hl y Hy).
      * unfold upd_loc. rewrite !Z.eqb_refl. reflexivity.
      * intros h' Hh. unfold upd_loc. assert (E : (g =? h') = false) by (apply Z.eqb_neq; congruence).
        rewrite E. exact (Hg h' Hh).
    + apply Z.eqb_neq in Eh. cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|a r]; [exact I |].
      unfold rel. cbn [cstk cmem cev cloc cglo]. repeat split; try assumption.
      * unfold upd_loc. apply Z.eqb_neq in Eh. rewrite Eh. exact HL.
      * intros h' Hh. unfold upd_loc. destruct (h =? h'); [reflexivity | exact (Hg h' Hh)].
  - (* const *) cbn [pstep1]. unfold rel, with_stk. cbn [cstk cmem cev cloc cglo]. rewrite Hk. repeat split; assumption.
  - (* float const *) cbn [pstep1]. unfold rel, with_stk. cbn [cstk cmem cev cloc cglo]. rewrite Hk. repeat split; assumption.
  - (* unary *)
    cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|a r]; [exact I |].
    unfold rel, with_stk. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
  - (* binary *)
    cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|b [|a r]]; try exact I.
    unfold rel, with_stk. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
  - (* load *)
    cbn [pstep1]. rewrite Hk, Hm. destruct (cstk s) as [|a r]; [exact I |].
    unfold rel, with_stk. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
  - (* store *)
    cbn [pstep1]. rewrite Hk, Hm. destruct (cstk s) as [|v [|a r]]; try exact I.
    unfold rel. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
  - (* drop *)
    cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|a r]; [exact I |].
    unfold rel, with_stk. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
  - (* select *)
    cbn [pstep1]. rewrite Hk. destruct (cstk s) as [|c [|b [|a r]]]; try exact I.
    unfold rel, with_stk. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
  - (* memory.copy *)
    cbn [pstep1]. rewrite Hk, Hm. destruct (cstk s) as [|n [|sr [|d r]]]; try exact I.
    unfold rel. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
  - (* memory.fill *)
    cbn [pstep1]. rewrite Hk, Hm. destruct (cstk s) as [|n [|v [|d r]]]; try exact I.
    unfold rel. cbn [cstk cmem cev cloc cglo]. repeat split; assumption.
Qed.

Definition list_gl (f : nat) : Prop :=
  forall ns s s' tr o, run uo bo O f ns s = (tr, o) -> rel s s' ->
  (forall q i, In (q, i) (plains ns) -> uses i = false) ->
  keeps (cposs ns) tr ->
  exists tr' o', run uo bo O f (tglob ns) s' = (tr', o') /\ trel tr tr' /\ orel o o'.

Definition node_gl (f : nat) : Prop :=
  forall n s s' tr o, node_run uo bo O (run uo bo O f) n s = (tr, o) -> rel s s' ->
  (forall q i, In (q, i) (plains1 n) -> uses i = false) ->
  keeps (cposs1 n) tr ->
  exists tr' o', node_run uo bo O (run uo bo O f) (tglob1 n) s' = (tr', o') /\ trel tr tr' /\ orel o o'.

Lemma trel_one : forall p s s', rel s s' -> trel [(p, s)] [(p, s')].
Proof. intros p s s' H. constructor; [split; [reflexivity | exact H] | constructor]. Qed.

Lemma trel_cons : forall p s s' t t', rel s s' -> trel t t' -> trel ((p, s) :: t) ((p, s') :: t').
Proof. intros p s s' t t' H Ht. constructor; [split; [reflexivity | exact H] | exact Ht]. Qed.

Lemma node_gl_step : forall f, list_gl f -> node_gl f.
Proof.
  intros f IH n s s' tr o E Hr Hm Hc.
  pose proof Hr as (Hk & Hmem & He & Hl & HL & Hg).
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm].
  - (* not control *)
    cbn [node_run] in E. injection E as <- <-. cbn [tglob1 node_run].
    pose proof (plain_gl i s s' Hr (Hm pos i (or_introl eq_refl))) as Hp.
    destruct (pstep1 uo bo i s) as [t|]; destruct (pstep1 uo bo (tg_plain i) s') as [t'|]; try contradiction.
    + exists [(pos, s')], (ONext t'). split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact Hp].
    + exists [(pos, s')], OTrap. split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact I].
  - (* a block *)
    rewrite tglob1_block. cbn [node_run] in E |- *.
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb. injection E as <- <-.
    destruct (IH body (with_stk s []) (with_stk s' []) t ob Eb (rel_stk s s' [] Hr) Hm
                (fun q y Hq Hy => Hc q y Hq (or_intror Hy))) as (t' & ob' & Eb' & Ht & Ho).
    rewrite Eb'. exists ((pos, s') :: t'), (leave res (cstk s') ob').
    split; [reflexivity |]. split; [exact (trel_cons pos s s' t t' Hr Ht) |].
    rewrite Hk. exact (orel_leave res (cstk s) ob ob' Ho).
  - (* a loop *)
    rewrite tglob1_loop. cbn [node_run] in E |- *.
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb.
    assert (Hpre : exists rest0, tr = (pos, s) :: t ++ rest0).
    { destruct ob as [s1 | [|l] s1 | s1 | |]; try (injection E as <- _; exists []; rewrite app_nil_r; reflexivity).
      destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2].
      injection E as <- _. exists t2. reflexivity. }
    assert (Hcb : keeps (cposs body) t).
    { destruct Hpre as [rest0 ->]. intros q y Hq Hy. apply (Hc q y Hq). right. apply in_or_app. left. exact Hy. }
    destruct (IH body (with_stk s []) (with_stk s' []) t ob Eb (rel_stk s s' [] Hr) Hm Hcb)
      as (t' & ob' & Eb' & Ht & Ho).
    rewrite Eb'. cbv beta iota.
    destruct ob as [s1 | [|l] s1 | s1 | |].
    2: { (* a branch to the loop: its body again *)
         destruct ob' as [s1' | [|l'] s1' | s1' | |]; cbn [orel] in Ho; try contradiction;
           [| destruct Ho as [Ho _]; discriminate Ho].
         destruct Ho as [_ Ho].
         destruct (run uo bo O f [NLoop pos res body] (with_stk s1 (cstk s))) as [t2 o2] eqn:E2.
         injection E as <- <-.
         assert (Hc2 : keeps (cposs [NLoop pos res body]) t2).
         { intros q y Hq Hy. apply (Hc q y (cposs_one _ _ Hq)). right. apply in_or_app. right. exact Hy. }
         assert (Hr2 : rel (with_stk s1 (cstk s)) (with_stk s1' (cstk s'))).
         { rewrite Hk. exact (rel_stk s1 s1' (cstk s) Ho). }
         destruct (IH [NLoop pos res body] (with_stk s1 (cstk s)) (with_stk s1' (cstk s')) t2 o2 E2 Hr2
                     (fun q i Hi => Hm q i (plains_one _ _ Hi)) Hc2) as (t2' & o2' & E2' & Ht2 & Ho2).
         rewrite tglob_loop_one in E2'. rewrite E2'.
         exists ((pos, s') :: t' ++ t2'), o2'. split; [reflexivity |]. split; [| exact Ho2].
         apply trel_cons; [exact Hr |]. apply Forall2_app; assumption. }
    all: injection E as <- <-; exists ((pos, s') :: t'), (leave res (cstk s') ob');
      (split; [destruct ob' as [s1' | [|l'] s1' | s1' | |]; cbn [orel] in Ho; try contradiction; try reflexivity;
               destruct Ho as [Ho _]; discriminate Ho |]);
      (split; [exact (trel_cons pos s s' t t' Hr Ht) | rewrite Hk; exact (orel_leave res (cstk s) _ ob' Ho)]).
  - (* an if *)
    rewrite tglob1_if. cbn [node_run] in E |- *. rewrite Hk.
    destruct (cstk s) as [|c st] eqn:Ek.
    + injection E as <- <-. exists [(pos, s')], OTrap.
      split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact I].
    + destruct (u32 c =? 0).
      * destruct (run uo bo O f els (with_stk s [])) as [t ob] eqn:Eb. injection E as <- <-.
        destruct (IH els (with_stk s []) (with_stk s' []) t ob Eb (rel_stk s s' [] Hr)
                    (fun q i Hi => Hm q i (in_or_app _ _ _ (or_intror Hi)))
                    (fun q y Hq Hy => Hc q y (in_or_app _ _ _ (or_intror Hq)) (or_intror Hy)))
          as (t' & ob' & Eb' & Ht & Ho).
        rewrite Eb'. exists ((pos, s') :: t'), (leave res st ob').
        split; [reflexivity |]. split; [exact (trel_cons pos s s' t t' Hr Ht) | exact (orel_leave res st ob ob' Ho)].
      * destruct (run uo bo O f thn (with_stk s [])) as [t ob] eqn:Eb. injection E as <- <-.
        destruct (IH thn (with_stk s []) (with_stk s' []) t ob Eb (rel_stk s s' [] Hr)
                    (fun q i Hi => Hm q i (in_or_app _ _ _ (or_introl Hi)))
                    (fun q y Hq Hy => Hc q y (in_or_app _ _ _ (or_introl Hq)) (or_intror Hy)))
          as (t' & ob' & Eb' & Ht & Ho).
        rewrite Eb'. exists ((pos, s') :: t'), (leave res st ob').
        split; [reflexivity |]. split; [exact (trel_cons pos s s' t t' Hr Ht) | exact (orel_leave res st ob ob' Ho)].
  - (* br *)
    cbn [node_run] in E. injection E as <- <-. exists [(pos, s')], (OBr lb s').
    split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | split; [reflexivity | exact Hr]].
  - (* br_if *)
    cbn [tglob1 node_run] in E |- *. rewrite Hk. destruct (cstk s) as [|c st] eqn:Ek.
    + injection E as <- <-. exists [(pos, s')], OTrap.
      split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact I].
    + injection E as <- <-. destruct (u32 c =? 0).
      * exists [(pos, s')], (ONext (with_stk s' st)). split; [reflexivity |].
        split; [exact (trel_one pos s s' Hr) | exact (rel_stk s s' st Hr)].
      * exists [(pos, s')], (OBr lb (with_stk s' st)). split; [reflexivity |].
        split; [exact (trel_one pos s s' Hr) | split; [reflexivity | exact (rel_stk s s' st Hr)]].
  - (* br_table *)
    cbn [tglob1 node_run] in E |- *. rewrite Hk. destruct (cstk s) as [|c st] eqn:Ek.
    + injection E as <- <-. exists [(pos, s')], OTrap.
      split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact I].
    + injection E as <- <-. exists [(pos, s')], (OBr (nth (Z.to_nat (u32 c)) ls d) (with_stk s' st)).
      split; [reflexivity |].
      split; [exact (trel_one pos s s' Hr) | split; [reflexivity | exact (rel_stk s s' st Hr)]].
  - (* return *)
    cbn [node_run] in E. injection E as <- <-. exists [(pos, s')], (ORet s').
    split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact Hr].
  - (* unreachable *)
    cbn [node_run] in E. injection E as <- <-. exists [(pos, s')], OTrap.
    split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact I].
  - (* a call *)
    cbn [tglob1 node_run] in E |- *. rewrite Hk, He.
    assert (Hkeep : oglo O (cev s) g = cglo s g).
    { apply (Hc pos s); [left; reflexivity |]. injection E as <- _. left. reflexivity. }
    injection E as <- <-.
    destruct (np <=? length (cstk s))%nat.
    + eexists. eexists. split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) |].
      cbn [orel]. unfold rel. cbn [cstk cmem cev cloc cglo].
      split; [reflexivity |]. split; [reflexivity |]. split; [reflexivity |]. split; [exact Hl |].
      split; [rewrite Hkeep; exact HL | intros h _; reflexivity].
    + exists [(pos, s')], OTrap. split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact I].
  - (* another instruction *)
    cbn [tglob1 node_run] in E |- *. rewrite Hk, He.
    injection E as <- <-.
    destruct (np <=? length (cstk s))%nat.
    + eexists. eexists. split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) |].
      cbn [orel]. unfold rel. cbn [cstk cmem cev cloc cglo].
      split; [reflexivity |]. split; [destruct wm; [reflexivity | exact Hmem] |]. split; [reflexivity |].
      split; [exact Hl |]. split; [exact HL | exact Hg].
    + exists [(pos, s')], OTrap. split; [reflexivity |]. split; [exact (trel_one pos s s' Hr) | exact I].
Qed.

Theorem gl_fuel : forall f, list_gl f.
Proof.
  induction f as [|f IH]; intros ns s s' tr o Hr Hrel Hm Hc.
  - cbn [run] in Hr |- *. injection Hr as <- <-. exists [], OFuel. split; [reflexivity |]. split; [constructor | exact I].
  - destruct ns as [|n r].
    + cbn [run] in Hr. injection Hr as <- <-. exists [], (ONext s').
      split; [reflexivity |]. split; [constructor | exact Hrel].
    + rewrite tglob_cons. cbn [run] in Hr |- *.
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      assert (Hpre : exists rest0, tr = t1 ++ rest0).
      { destruct o1 as [s2 | lb s2 | s2 | |]; try (injection Hr as <- _; exists []; rewrite app_nil_r; reflexivity).
        destruct (run uo bo O f r s2) as [t2 o2]. injection Hr as <- _. exists t2. reflexivity. }
      assert (Hc1 : keeps (cposs1 n) t1).
      { destruct Hpre as [rest0 ->]. intros q y Hq Hy. apply (Hc q y (cposs_first n r q Hq)).
        apply in_or_app. left. exact Hy. }
      destruct (node_gl_step f IH n s s' t1 o1 E1 Hrel (fun q i Hi => Hm q i (plains_first n r _ Hi)) Hc1)
        as (t1' & o1' & E1' & Ht1 & Ho1).
      rewrite E1'. cbv beta iota.
      destruct o1 as [s2 | lb s2 | s2 | |].
      2-5: (injection Hr as <- <-; exists t1', o1';
            split; [destruct o1' as [s2' | lb' s2' | s2' | |]; cbn [orel] in Ho1; try contradiction; reflexivity |];
            split; [exact Ht1 | exact Ho1]).
      destruct o1' as [s2' | lb' s2' | s2' | |]; cbn [orel] in Ho1; try contradiction.
      destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as <- <-.
      assert (Hc2 : keeps (cposs r) t2).
      { intros q y Hq Hy. apply (Hc q y (cposs_rest n r q Hq)). apply in_or_app. right. exact Hy. }
      destruct (IH r s2 s2' t2 o2 E2 Ho1 (fun q i Hi => Hm q i (plains_rest n r _ Hi)) Hc2)
        as (t2' & o2' & E2' & Ht2 & Ho2).
      rewrite E2'. exists (t1' ++ t2'), o2'. split; [reflexivity |]. split; [| exact Ho2].
      apply Forall2_app; assumption.
Qed.

End GlobalLocal.

(* A run of the tree in which every call left global `g` as it found it, and
   the run of the rewritten tree from a state related to its first. *)
Theorem global_local_run : forall uo bo O g L fuel tree s s' tr o,
  run uo bo O fuel tree s = (tr, o) ->
  rel g L s s' ->
  fresh L tree = true ->
  keeps O g (cposs tree) tr ->
  exists tr' o',
    run uo bo O fuel (tglob g L tree) s' = (tr', o') /\ trel g L tr tr' /\ orel g L o o'.
Proof.
  intros uo bo O g L fuel tree s s' tr o Hr Hrel Hf Hc.
  apply (gl_fuel uo bo O g L fuel tree s s' tr o Hr Hrel); [| exact Hc].
  intros q i Hi. unfold fresh in Hf. rewrite forallb_forall in Hf.
  specialize (Hf (q, i) Hi). cbn [snd] in Hf. apply negb_true_iff in Hf. exact Hf.
Qed.

Print Assumptions global_local_run.

(* Every state has one related to it: the same, with `L` holding what `g`
   holds. *)
Definition with_local (g L : Z) (s : cst) : cst :=
  mkC (upd_loc (cloc s) L (cglo s g)) (cstk s) (cmem s) (cglo s) (cev s).

Lemma rel_with_local : forall g L s, rel g L s (with_local g L s).
Proof.
  intros g L s. unfold rel, with_local. cbn [cstk cmem cev cloc cglo].
  repeat split; try reflexivity.
  - intros x Hx. unfold upd_loc. assert (E : (L =? x) = false) by (apply Z.eqb_neq; congruence).
    rewrite E. reflexivity.
  - unfold upd_loc. rewrite Z.eqb_refl. reflexivity.
Qed.

(* A state of the one run at a byte has a related state of the other at
   that byte, both ways. *)
Lemma trel_in : forall g L t t' p x,
  trel g L t t' -> In (p, x) t -> exists x', In (p, x') t' /\ rel g L x x'.
Proof.
  intros g L t t' p x H. induction H as [|e e' t t' [He Hr] _ IH]; intros Hin; [contradiction |].
  destruct Hin as [-> | Hin].
  - destruct e' as [p' x']. cbn [fst snd] in *. subst p'. exists x'. split; [left; reflexivity | exact Hr].
  - destruct (IH Hin) as (x' & Hx & Hrx). exists x'. split; [right; exact Hx | exact Hrx].
Qed.

Lemma trel_in_inv : forall g L t t' p x',
  trel g L t t' -> In (p, x') t' -> exists x, In (p, x) t /\ rel g L x x'.
Proof.
  intros g L t t' p x' H. induction H as [|e e' t t' [He Hr] _ IH]; intros Hin; [contradiction |].
  destruct Hin as [-> | Hin].
  - destruct e as [p0 x]. cbn [fst snd] in *. subst p0. exists x. split; [left; reflexivity | exact Hr].
  - destruct (IH Hin) as (x & Hx & Hrx). exists x. split; [right; exact Hx | exact Hrx].
Qed.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* `global.get 5 ; local.set 7 ; call 9 ; local.get 7 ; call 3 ; global.set 5`
   with global 5 read as local 40. *)
Example ex_tglob : tglob 5 40
  [ NPlain 0 (QGGet 5); NPlain 2 (QSet 7); NCall 4 9 0 0; NPlain 6 (QGet 7); NCall 8 3 1 0; NPlain 10 (QGSet 5) ]
  = [ NPlain 0 (QGet 40); NPlain 2 (QSet 7); NCall 4 9 0 0; NPlain 6 (QGet 7); NCall 8 3 1 0; NPlain 10 (QSet 40) ].
Proof. vm_compute. reflexivity. Qed.

(* Another global stays. *)
Example ex_tglob_other : tglob 5 40 [ NPlain 0 (QGGet 4); NPlain 2 (QGSet 4) ]
  = [ NPlain 0 (QGGet 4); NPlain 2 (QGSet 4) ].
Proof. vm_compute. reflexivity. Qed.

(* A tree that names the local is not one the theorem speaks of. *)
Example ex_fresh : fresh 40 [ NPlain 0 (QGGet 5); NPlain 2 (QSet 7) ] = true.
Proof. vm_compute. reflexivity. Qed.

Example ex_not_fresh : fresh 7 [ NPlain 0 (QGGet 5); NPlain 2 (QSet 7) ] = false.
Proof. vm_compute. reflexivity. Qed.
