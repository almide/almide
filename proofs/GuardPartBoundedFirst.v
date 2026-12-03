(* GuardPartBoundedFirst.v -- THE BOUNDED RUN IS THE REFERENCE RUN UP TO THE
   FIRST ACCESS PAST THE END.

   GuardPartBounded.v's `runb_cut` says the run in a memory that ends is the
   reference run whole, or the reference run cut off in a trap at one of its
   events. It does not say WHICH event. Here, of one list whose instructions
   stand at places no two of which are the same (`NoDup (poss ns)`: what a
   tree read from a body has):

     runb_first   one of two:
                  - the bounded run IS the reference run, and at every event
                    of it that stands at an instruction of the list that is
                    not control, that instruction is in memory;
                  - or the bounded run ends in a trap, its events are the
                    reference run's up to and with an event `(pos, sx)`, an
                    instruction `i` of the list that is not control stands at
                    `pos` and is NOT in memory in `sx`, and at every event
                    BEFORE it that stands at such an instruction the
                    instruction is in memory.

   So the bounded run and the reference run are the same up to the first
   event at which an instruction of the list reads or writes past the end,
   and the bounded run traps there.

   NOT SAID:
   - the same of a module's execution through its calls (`mfunb`): this is of
     one list, its calls answered by the table. A called function's accesses
     are not this list's instructions.
   - that `sz` is the size an engine's memory has (GuardPartBounded.v).
   - anything of a list two of whose instructions stand at one place. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardPartModExec GuardPartBounded.
Import ListNotations.
Open Scope Z_scope.

(* ══ AN INSTRUCTION THAT IS NOT CONTROL STANDS AT A PLACE OF THE TREE ═══ *)

Lemma plains_poss_all : forall b,
  Forall (fun n => forall q i, In (q, i) (plains1 n) -> In q (poss1 n)) b ->
  forall q i, In (q, i) (flat_map plains1 b) -> In q (flat_map poss1 b).
Proof.
  induction b as [|n r IH]; intros Hall q i Hin; [destruct Hin |].
  cbn [flat_map] in *. inversion Hall as [| n' r' Hn Hr]; subst.
  apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
  - left. exact (Hn q i Hin).
  - right. exact (IH Hr q i Hin).
Qed.

Lemma plains1_poss : forall n q i, In (q, i) (plains1 n) -> In q (poss1 n).
Proof.
  apply (each_node (fun n => forall q i, In (q, i) (plains1 n) -> In q (poss1 n))).
  - intros p res body Hb q i Hin. cbn [plains1 poss1] in *. right. exact (plains_poss_all body Hb q i Hin).
  - intros p res body Hb q i Hin. cbn [plains1 poss1] in *. right. exact (plains_poss_all body Hb q i Hin).
  - intros p res he thn els Ht He q i Hin. cbn [plains1 poss1] in *. right.
    apply in_app_or in Hin. apply in_or_app. destruct Hin as [Hin | Hin].
    + left. exact (plains_poss_all thn Ht q i Hin).
    + right. exact (plains_poss_all els He q i Hin).
  - intros n. destruct n; try exact I; intros q i0 Hin; cbn [plains1] in Hin; try (destruct Hin; fail).
    destruct Hin as [E | []]. injection E as <- _. cbn [poss1 npos]. left. reflexivity.
Qed.

Lemma plains_poss : forall ns q i, In (q, i) (plains ns) -> In q (poss ns).
Proof.
  intros ns. apply plains_poss_all. apply Forall_forall. intros n _. exact (plains1_poss n).
Qed.

Lemma no_plain_at : forall ns pos, ~ In pos (poss ns) -> forall i, ~ In (pos, i) (plains ns).
Proof.
  intros ns pos Hn i Hi. exact (Hn (plains_poss ns pos i Hi)).
Qed.

Lemma no_plain_at2 : forall l1 l2 pos,
  ~ In pos (poss l1 ++ poss l2) -> forall i, ~ In (pos, i) (plains l1 ++ plains l2).
Proof.
  intros l1 l2 pos Hn i Hi. apply Hn. apply in_app_or in Hi. apply in_or_app.
  destruct Hi as [Hi | Hi]; [left; exact (plains_poss l1 pos i Hi) | right; exact (plains_poss l2 pos i Hi)].
Qed.

(* Two parts whose places are apart: an instruction of either at a place of
   one is that one's. *)
Lemma part_l : forall (q1 q2 : list nat) (p1 p2 : list (nat * plain)) p i,
  NoDup (q1 ++ q2) -> (forall p' i', In (p', i') p2 -> In p' q2) ->
  In (p, i) (p1 ++ p2) -> In p q1 -> In (p, i) p1.
Proof.
  intros q1 q2 p1 p2 p i Hn H2 Hi Hp. apply in_app_or in Hi. destruct Hi as [Hi | Hi]; [exact Hi |].
  exfalso. exact (nodup_app_disj _ _ _ p Hn Hp (H2 p i Hi)).
Qed.

Lemma part_r : forall (q1 q2 : list nat) (p1 p2 : list (nat * plain)) p i,
  NoDup (q1 ++ q2) -> (forall p' i', In (p', i') p1 -> In p' q1) ->
  In (p, i) (p1 ++ p2) -> In p q2 -> In (p, i) p2.
Proof.
  intros q1 q2 p1 p2 p i Hn H1 Hi Hp. apply in_app_or in Hi. destruct Hi as [Hi | Hi]; [| exact Hi].
  exfalso. exact (nodup_app_disj _ _ _ p Hn (H1 p i Hi) Hp).
Qed.

(* ══ EVERY ACCESS IN MEMORY, OVER A TRACE ══════════════════════════════ *)

Lemma all_in_nil : forall sz ps, all_in sz ps [].
Proof. intros sz ps p sx i Hi. destruct Hi. Qed.

Lemma all_in_none : forall sz t, all_in sz [] t.
Proof. intros sz t p sx i _ Hq. destruct Hq. Qed.

Lemma all_in_app : forall sz ps t1 t2, all_in sz ps t1 -> all_in sz ps t2 -> all_in sz ps (t1 ++ t2).
Proof.
  intros sz ps t1 t2 H1 H2 p sx i Hi Hq.
  apply in_app_or in Hi. destruct Hi as [Hi | Hi]; [exact (H1 p sx i Hi Hq) | exact (H2 p sx i Hi Hq)].
Qed.

Lemma all_in_cons : forall sz ps pos s t,
  (forall i, ~ In (pos, i) ps) -> all_in sz ps t -> all_in sz ps ((pos, s) :: t).
Proof.
  intros sz ps pos s t Hno H p sx i Hi Hq.
  destruct Hi as [Hi | Hi]; [| exact (H p sx i Hi Hq)].
  exfalso. assert (E : p = pos) by congruence. subst p. exact (Hno i Hq).
Qed.

(* From the instructions of a part to those of the whole, for events that
   stand in the part. *)
Lemma all_in_lift : forall sz ps ps' qs t,
  all_in sz ps t -> (forall p x, In (p, x) t -> In p qs) ->
  (forall p i, In (p, i) ps' -> In p qs -> In (p, i) ps) -> all_in sz ps' t.
Proof.
  intros sz ps ps' qs t H Ht Hp p sx i Hi Hq.
  exact (H p sx i Hi (Hp p i Hq (Ht p sx Hi))).
Qed.

(* ══ CUT AT THE FIRST ACCESS PAST THE END ══════════════════════════════ *)

(* `tb` is `t` up to and with an event at which an instruction of `ps` is not
   in memory, every instruction of `ps` at an event before it in memory. *)
Definition cut_first (sz : nat -> Z) (ps : list (nat * plain)) (tb t : trace) : Prop :=
  exists pre pos sx i post,
    t = pre ++ (pos, sx) :: post /\ tb = pre ++ [(pos, sx)]
    /\ In (pos, i) ps /\ in_mem (sz (cev sx)) i sx = false /\ all_in sz ps pre.

Definition first_out (sz : nat -> Z) (ps : list (nat * plain)) (b r : trace * outcome) : Prop :=
  (b = r /\ all_in sz ps (fst r)) \/ (snd b = OTrap /\ cut_first sz ps (fst b) (fst r)).

Lemma cut_first_right : forall sz ps tb t more, cut_first sz ps tb t -> cut_first sz ps tb (t ++ more).
Proof.
  intros sz ps tb t more (pre & pos & sx & i & post & Et & Etb & Hi & Hm & Hp).
  exists pre, pos, sx, i, (post ++ more).
  split; [| split; [exact Etb | split; [exact Hi | split; [exact Hm | exact Hp]]]].
  rewrite Et. rewrite <- app_assoc. reflexivity.
Qed.

Lemma cut_first_left : forall sz ps hd tb t,
  all_in sz ps hd -> cut_first sz ps tb t -> cut_first sz ps (hd ++ tb) (hd ++ t).
Proof.
  intros sz ps hd tb t Hh (pre & pos & sx & i & post & Et & Etb & Hi & Hm & Hp).
  exists (hd ++ pre), pos, sx, i, post. subst t tb.
  split; [apply app_assoc |]. split; [apply app_assoc |]. split; [exact Hi |]. split; [exact Hm |].
  exact (all_in_app sz ps hd pre Hh Hp).
Qed.

Lemma cut_first_cons : forall sz ps pos s tb t,
  (forall i, ~ In (pos, i) ps) -> cut_first sz ps tb t -> cut_first sz ps ((pos, s) :: tb) ((pos, s) :: t).
Proof.
  intros sz ps pos s tb t Hno H.
  apply (cut_first_left sz ps [(pos, s)] tb t); [| exact H].
  apply all_in_cons; [exact Hno | apply all_in_nil].
Qed.

Lemma cut_first_lift : forall sz ps ps' qs tb t,
  cut_first sz ps tb t -> (forall p x, In (p, x) t -> In p qs) ->
  (forall p i, In (p, i) ps' -> In p qs -> In (p, i) ps) -> incl ps ps' -> cut_first sz ps' tb t.
Proof.
  intros sz ps ps' qs tb t (pre & pos & sx & i & post & Et & Etb & Hi & Hm & Hp) Ht Hq Hinc.
  exists pre, pos, sx, i, post.
  split; [exact Et |]. split; [exact Etb |]. split; [exact (Hinc _ Hi) |]. split; [exact Hm |].
  apply (all_in_lift sz ps ps' qs pre Hp); [| exact Hq].
  intros p x Hx. apply (Ht p x). rewrite Et. apply in_or_app. left. exact Hx.
Qed.

Lemma first_out_lift : forall sz ps ps' qs b r,
  first_out sz ps b r -> (forall p x, In (p, x) (fst r) -> In p qs) ->
  (forall p i, In (p, i) ps' -> In p qs -> In (p, i) ps) -> incl ps ps' -> first_out sz ps' b r.
Proof.
  intros sz ps ps' qs b r [[E Ha] | [Eo Hc]] Ht Hq Hinc.
  - left. split; [exact E |]. exact (all_in_lift sz ps ps' qs (fst r) Ha Ht Hq).
  - right. split; [exact Eo |]. exact (cut_first_lift sz ps ps' qs (fst b) (fst r) Hc Ht Hq Hinc).
Qed.

Lemma first_out_same_ps : forall sz ps ps' b r, ps = ps' -> first_out sz ps b r -> first_out sz ps' b r.
Proof. intros sz ps ps' b r E H. rewrite <- E. exact H. Qed.

(* The same events first on both sides, every access of them in memory. *)
Lemma first_out_pre : forall sz ps hd tb ob t o,
  all_in sz ps hd -> first_out sz ps (tb, ob) (t, o) -> first_out sz ps (hd ++ tb, ob) (hd ++ t, o).
Proof.
  intros sz ps hd tb ob t o Hh [[E Ha] | [Eo Hc]].
  - injection E as E1 E2. subst tb ob. left. split; [reflexivity |].
    cbn [fst] in Ha. cbn [fst]. exact (all_in_app sz ps hd t Hh Ha).
  - cbn [fst snd] in Eo, Hc. subst ob. right. cbn [fst snd]. split; [reflexivity |].
    exact (cut_first_left sz ps hd tb t Hh Hc).
Qed.

(* An instruction that runs a list inside: its own event first, at a place no
   instruction of `ps` stands at, and the end passed through `g`. *)
Lemma first_out_wrap : forall sz ps pos s (g : outcome -> outcome) tb ob t o,
  g OTrap = OTrap -> (forall i, ~ In (pos, i) ps) ->
  first_out sz ps (tb, ob) (t, o) -> first_out sz ps ((pos, s) :: tb, g ob) ((pos, s) :: t, g o).
Proof.
  intros sz ps pos s g tb ob t o Hg Hno [[E Ha] | [Eo Hc]].
  - injection E as E1 E2. subst tb ob. left. split; [reflexivity |].
    cbn [fst] in Ha. cbn [fst]. exact (all_in_cons sz ps pos s t Hno Ha).
  - cbn [fst snd] in Eo, Hc. subst ob. right. cbn [fst snd]. split; [exact Hg |].
    exact (cut_first_cons sz ps pos s tb t Hno Hc).
Qed.

Section First.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

(* One instruction, when the lists it runs inside are so related. *)
Lemma bnode_first : forall sz O f recb,
  (forall ns s, NoDup (poss ns) -> first_out sz (plains ns) (recb ns s) (run uo bo O f ns s)) ->
  forall n s, NoDup (poss1 n) ->
    first_out sz (plains1 n) (bnode sz (node_run uo bo O) recb n s) (node_run uo bo O (run uo bo O f) n s).
Proof.
  intros sz O f recb IH n s Hnd.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l | pos ls d | pos | pos
                | pos x np nr | pos np nr wm]; cbn [bnode node_run plains1];
    try (left; split; [reflexivity | apply all_in_none]).
  - (* an instruction that is not control *)
    destruct (in_mem (sz (cev s)) i s) eqn:Ei.
    + left. split; [reflexivity |]. cbn [fst]. intros p sx i0 Hi Hq.
      destruct Hi as [Hi | []]. destruct Hq as [Hq | []].
      assert (E1 : sx = s) by congruence. assert (E2 : i0 = i) by congruence. subst sx i0. exact Ei.
    + right. split; [reflexivity |]. unfold cut_first. exists [], pos, s, i, []. cbn [fst].
      split; [reflexivity |]. split; [reflexivity |]. split; [left; reflexivity |].
      split; [exact Ei | apply all_in_nil].
  - (* block *)
    cbn [poss1] in Hnd. apply NoDup_cons_iff in Hnd. destruct Hnd as [Hnot Hnd'].
    destruct (recb body (with_stk s [])) as [tb ob] eqn:Eb.
    destruct (run uo bo O f body (with_stk s [])) as [t o] eqn:Er.
    pose proof (IH body (with_stk s []) Hnd') as Hin. rewrite Eb, Er in Hin.
    exact (first_out_wrap sz (plains body) pos s (leave res (cstk s)) tb ob t o eq_refl (no_plain_at body pos Hnot) Hin).
  - (* loop *)
    pose proof Hnd as Hloop.
    cbn [poss1] in Hnd. apply NoDup_cons_iff in Hnd. destruct Hnd as [Hnot Hnd'].
    destruct (recb body (with_stk s [])) as [tb ob] eqn:Eb.
    destruct (run uo bo O f body (with_stk s [])) as [t o] eqn:Er.
    pose proof (IH body (with_stk s []) Hnd') as Hin. rewrite Eb, Er in Hin.
    cbv beta iota.
    destruct Hin as [[E Ha] | [Eo Hc]].
    + (* the body's run the same *)
      injection E as E1 E2. subst tb ob. cbn [fst] in Ha.
      destruct o as [s' | l s' | s' | |]; cbv beta iota;
        try (left; split; [reflexivity |]; cbn [fst];
             exact (all_in_cons sz _ pos s t (no_plain_at body pos Hnot) Ha)).
      destruct l as [|l]; cbv beta iota;
        [| left; split; [reflexivity |]; cbn [fst];
           exact (all_in_cons sz _ pos s t (no_plain_at body pos Hnot) Ha)].
      (* a branch to the loop: the loop again *)
      assert (Hl : NoDup (poss [NLoop pos res body])).
      { unfold poss. cbn [flat_map]. rewrite app_nil_r. exact Hloop. }
      destruct (recb [NLoop pos res body] (with_stk s' (cstk s))) as [tb2 ob2] eqn:Eb2.
      destruct (run uo bo O f [NLoop pos res body] (with_stk s' (cstk s))) as [t2 o2] eqn:Er2.
      pose proof (IH [NLoop pos res body] (with_stk s' (cstk s)) Hl) as Hin2. rewrite Eb2, Er2 in Hin2.
      pose proof (first_out_same_ps sz _ _ _ _ (app_nil_r (flat_map plains1 body)) Hin2) as Hin2'.
      cbv beta iota.
      apply (first_out_wrap sz _ pos s (fun o0 => o0) (t ++ tb2) ob2 (t ++ t2) o2 eq_refl (no_plain_at body pos Hnot)).
      exact (first_out_pre sz _ t tb2 ob2 t2 o2 Ha Hin2').
    + (* the body's run cut off *)
      cbn [fst snd] in Eo, Hc. subst ob. right. cbv beta iota. cbn [fst snd leave]. split; [reflexivity |].
      destruct o as [s' | l s' | s' | |]; cbv beta iota; cbn [fst];
        try exact (cut_first_cons sz _ pos s tb t (no_plain_at body pos Hnot) Hc).
      destruct l as [|l]; cbv beta iota; cbn [fst];
        [| exact (cut_first_cons sz _ pos s tb t (no_plain_at body pos Hnot) Hc)].
      destruct (run uo bo O f [NLoop pos res body] (with_stk s' (cstk s))) as [t2 o2]. cbn [fst].
      exact (cut_first_cons sz _ pos s tb (t ++ t2) (no_plain_at body pos Hnot) (cut_first_right sz _ tb t t2 Hc)).
  - (* if *)
    cbn [poss1] in Hnd. apply NoDup_cons_iff in Hnd. destruct Hnd as [Hnot Hnd'].
    destruct (cstk s) as [|c st].
    { left. split; [reflexivity |]. cbn [fst].
      apply all_in_cons; [exact (no_plain_at2 thn els pos Hnot) | apply all_in_nil]. }
    cbv beta iota.
    assert (Hbr : NoDup (poss (if u32 c =? 0 then els else thn))).
    { destruct (u32 c =? 0); [exact (NoDup_app_remove_l _ _ Hnd') | exact (NoDup_app_remove_r _ _ Hnd')]. }
    destruct (recb (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob] eqn:Eb.
    destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t o] eqn:Er.
    pose proof (IH _ (with_stk s []) Hbr) as Hin. rewrite Eb, Er in Hin.
    cbv beta iota.
    apply (first_out_wrap sz _ pos s (leave res st) tb ob t o eq_refl (no_plain_at2 thn els pos Hnot)).
    apply (first_out_lift sz (plains (if u32 c =? 0 then els else thn)) _
             (poss (if u32 c =? 0 then els else thn)) _ _ Hin).
    + intros p x Hx. exact (trace_poss uo bo O f _ _ _ _ Er p x Hx).
    + intros p i0 Hi. destruct (u32 c =? 0); intros Hp.
      * exact (part_r _ _ _ _ p i0 Hnd' (plains_poss thn) Hi Hp).
      * exact (part_l _ _ _ _ p i0 Hnd' (plains_poss els) Hi Hp).
    + destruct (u32 c =? 0); [apply incl_appr, incl_refl | apply incl_appl, incl_refl].
Qed.

Theorem runb_first : forall sz O fuel ns s, NoDup (poss ns) ->
  first_out sz (plains ns) (runb uo bo sz O fuel ns s) (run uo bo O fuel ns s).
Proof.
  intros sz O. unfold runb. induction fuel as [|f IH]; intros ns s Hnd.
  - left. split; [reflexivity |]. intros p sx i Hi. cbn in Hi. destruct Hi.
  - destruct ns as [|n r].
    + left. split; [reflexivity |]. intros p sx i Hi. cbn in Hi. destruct Hi.
    + rewrite grun_S, (run_S uo bo).
      unfold poss in Hnd. cbn [flat_map] in Hnd.
      pose proof (NoDup_app_remove_r _ _ Hnd) as Hn1. pose proof (NoDup_app_remove_l _ _ Hnd) as Hn2.
      destruct (bnode sz (node_run uo bo O) (grun (bnode sz (node_run uo bo O)) f) n s) as [tb1 ob1] eqn:Eb1.
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      pose proof (bnode_first sz O f (grun (bnode sz (node_run uo bo O)) f) IH n s Hn1) as Hnode.
      rewrite Eb1, E1 in Hnode.
      assert (Hnode' : first_out sz (plains1 n ++ plains r) (tb1, ob1) (t1, o1)).
      { apply (first_out_lift sz (plains1 n) _ (poss1 n) _ _ Hnode).
        - intros p x Hx. exact (node_trace_poss uo bo O f n s t1 o1 E1 p x Hx).
        - intros p i Hi Hp. exact (part_l _ _ _ _ p i Hnd (plains_poss r) Hi Hp).
        - apply incl_appl, incl_refl. }
      clear Hnode. cbv beta iota. unfold plains. cbn [flat_map].
      destruct Hnode' as [[E Ha] | [Eo Hc]].
      * injection E as E1' E2'. subst tb1 ob1. cbn [fst] in Ha.
        destruct o1 as [s' | l s' | s' | |]; cbv beta iota; try (left; split; [reflexivity | exact Ha]).
        destruct (grun (bnode sz (node_run uo bo O)) f r s') as [tb2 ob2] eqn:Eb2.
        destruct (run uo bo O f r s') as [t2 o2] eqn:E2.
        pose proof (IH r s' Hn2) as Hrest. rewrite Eb2, E2 in Hrest.
        cbv beta iota.
        apply (first_out_pre sz _ t1 tb2 ob2 t2 o2 Ha).
        apply (first_out_lift sz (plains r) _ (poss r) _ _ Hrest).
        -- intros p x Hx. exact (trace_poss uo bo O f r s' t2 o2 E2 p x Hx).
        -- intros p i Hi Hp. exact (part_r _ _ _ _ p i Hnd (plains1_poss n) Hi Hp).
        -- apply incl_appr, incl_refl.
      * cbn [fst snd] in Eo, Hc. subst ob1. right. cbv beta iota. split; [reflexivity |].
        destruct o1 as [s' | l s' | s' | |]; cbv beta iota; cbn [fst]; try exact Hc.
        destruct (run uo bo O f r s') as [t2 o2]. cbn [fst]. exact (cut_first_right sz _ tb1 t1 t2 Hc).
Qed.

End First.

Print Assumptions runb_first.
