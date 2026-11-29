(* Almide trust spine — what a run of a list of instructions leaves alone.

   GuardPath.v passes a block that closes before the access by forgetting
   what the block may have written: the locals it assigns, memory if it
   stores or calls, the globals if it sets one or calls (`scan_arm`, read off
   the bytes). This file says the same of the TREE (`wsum`) and proves it of
   the run of GuardWasmRef.v:

     `frame`       however a list of instructions ends (at its end, in a
                   branch, in a `return`), a local it does not assign holds
                   what it held, memory is the same unless the list may
                   write it, the globals are the same unless it may;
     `node_frame`  the same for one instruction, a loop that runs its body
                   again and again among them;
     `leave_stack`, `loop_stack`
                   a block, a loop or an `if` that comes to its end leaves
                   its values, as many as its type says, on the stack it was
                   entered on.

   That `wsum` lists the same locals in the same order as `scan_arm` is not
   proved: GuardPathAdequate.v's two readings of a path are compared by
   computation, and a difference there is a path nothing is claimed of. *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef.
Import ListNotations.
Open Scope Z_scope.

(* The locals assigned (latest first), whether memory may be written,
   whether a global may. *)
Definition wacc : Type := (list Z * bool * bool)%type.

Definition wplain (i : plain) (a : wacc) : wacc :=
  let '(xs, m, g) := a in
  match i with
  | QSet x => (x :: xs, m, g)
  | QTee x => (x :: xs, m, g)
  | QGSet _ => (xs, m, true)
  | QStore _ _ => (xs, true, g)
  | QCopy => (xs, true, g)
  | QFill => (xs, true, g)
  | _ => (xs, m, g)
  end.

(* One instruction, given what a list adds (`rec`). *)
Definition wnode (rec : list node -> wacc -> option wacc) (n : node) (a : wacc) : option wacc :=
  match n with
  | NPlain _ i => Some (wplain i a)
  | NBlock _ _ body => rec body a
  | NLoop _ _ body => rec body a
  | NIf _ _ _ thn els => match rec thn a with Some a1 => rec els a1 | None => None end
  | NCall _ _ _ _ => Some (fst (fst a), true, true)
  | NOther _ _ _ wm => Some (fst (fst a), snd (fst a) || wm, snd a)
  | _ => Some a
  end.

Fixpoint wsum (fuel : nat) (ns : list node) (a : wacc) : option wacc :=
  match fuel with
  | O => None
  | S f =>
      match ns with
      | [] => Some a
      | n :: r => match wnode (wsum f) n a with Some a1 => wsum f r a1 | None => None end
      end
  end.

Lemma wsum_cons_eq : forall f n r a,
  wsum (S f) (n :: r) a = match wnode (wsum f) n a with Some a1 => wsum f r a1 | None => None end.
Proof. reflexivity. Qed.

Lemma wsum_nil_eq : forall f a, wsum (S f) [] a = Some a.
Proof. reflexivity. Qed.

(* `s'` is `s` but for what `a` lists. *)
Definition framed (a : wacc) (s s' : cst) : Prop :=
  let '(xs, m, g) := a in
  (forall x, inb x xs = false -> cloc s' x = cloc s x)
  /\ (m = false -> cmem s' = cmem s)
  /\ (g = false -> cglo s' = cglo s).

(* `a'` lists all `a` lists. *)
Definition wle (a a' : wacc) : Prop :=
  let '(xs, m, g) := a in
  let '(xs', m', g') := a' in
  (forall x, inb x xs = true -> inb x xs' = true)
  /\ (m = true -> m' = true)
  /\ (g = true -> g' = true).

Lemma wle_refl : forall a, wle a a.
Proof. intros [[xs m] g]. cbn [wle]. repeat split; auto. Qed.

Lemma wle_trans : forall a b c, wle a b -> wle b c -> wle a c.
Proof.
  intros [[xs m] g] [[xs1 m1] g1] [[xs2 m2] g2] (A1 & B1 & C1) (A2 & B2 & C2).
  cbn [wle]. repeat split; auto.
Qed.

Lemma framed_refl : forall a s, framed a s s.
Proof. intros [[xs m] g] s. cbn [framed]. repeat split; auto. Qed.

Lemma framed_weaken : forall a a' s s', wle a a' -> framed a s s' -> framed a' s s'.
Proof.
  intros [[xs m] g] [[xs' m'] g'] s s' (A & B & C) (Hx & Hm & Hg). cbn [framed].
  split; [| split].
  - intros x E. apply Hx. destruct (inb x xs) eqn:Ex; [| reflexivity].
    rewrite (A x Ex) in E. discriminate E.
  - intro E. apply Hm. destruct m; [| reflexivity]. rewrite (B eq_refl) in E. discriminate E.
  - intro E. apply Hg. destruct g; [| reflexivity]. rewrite (C eq_refl) in E. discriminate E.
Qed.

Lemma framed_trans : forall a s s1 s2, framed a s s1 -> framed a s1 s2 -> framed a s s2.
Proof.
  intros [[xs m] g] s s1 s2 (Hx & Hm & Hg) (Hx' & Hm' & Hg'). cbn [framed].
  split; [| split].
  - intros x E. rewrite (Hx' x E). exact (Hx x E).
  - intro E. rewrite (Hm' E). exact (Hm E).
  - intro E. rewrite (Hg' E). exact (Hg E).
Qed.

(* The stack and the count of calls are not what `framed` is about. *)
Lemma framed_l : forall a s t s',
  cloc t = cloc s -> cmem t = cmem s -> cglo t = cglo s -> framed a t s' -> framed a s s'.
Proof.
  intros [[xs m] g] s t s' El Em Eg (Hx & Hm & Hg). cbn [framed].
  rewrite <- El, <- Em, <- Eg. repeat split; assumption.
Qed.

Lemma framed_r : forall a s t s',
  cloc t = cloc s' -> cmem t = cmem s' -> cglo t = cglo s' -> framed a s s' -> framed a s t.
Proof.
  intros [[xs m] g] s t s' El Em Eg (Hx & Hm & Hg). cbn [framed].
  rewrite El, Em, Eg. repeat split; assumption.
Qed.

Lemma wplain_le : forall i a, wle a (wplain i a).
Proof.
  intros i [[xs m] g].
  destruct i; cbn [wplain wle]; repeat split; auto;
    intros y E; cbn [inb]; rewrite E; apply orb_true_r.
Qed.

Lemma wnode_le : forall rec,
  (forall ns a a', rec ns a = Some a' -> wle a a') ->
  forall n a a1, wnode rec n a = Some a1 -> wle a a1.
Proof.
  intros rec IH n a a1 H.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [wnode] in H; try (injection H as <-; apply wle_refl).
  - injection H as <-. apply wplain_le.
  - exact (IH body a a1 H).
  - exact (IH body a a1 H).
  - destruct (rec thn a) as [at1|] eqn:Et; [| discriminate H].
    exact (wle_trans _ _ _ (IH thn a at1 Et) (IH els at1 a1 H)).
  - injection H as <-. destruct a as [[xs m] g]. cbn [wle fst snd]. repeat split; auto.
  - injection H as <-. destruct a as [[xs m] g]. cbn [wle fst snd]. repeat split; auto.
    intro E. rewrite E. reflexivity.
Qed.

Lemma wsum_le : forall f ns a a', wsum f ns a = Some a' -> wle a a'.
Proof.
  induction f as [|f IH]; intros ns a a' H; [discriminate H |].
  destruct ns as [|n r]; [rewrite wsum_nil_eq in H; injection H as <-; apply wle_refl |].
  rewrite wsum_cons_eq in H.
  destruct (wnode (wsum f) n a) as [a1|] eqn:En; [| discriminate H].
  exact (wle_trans _ _ _ (wnode_le (wsum f) IH n a a1 En) (IH r a1 a' H)).
Qed.

Section Frame.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The state a list of instructions ends in, when it ends in one. *)
Definition outst (o : outcome) (s' : cst) : Prop :=
  match o with
  | ONext s1 => s1 = s'
  | OBr _ s1 => s1 = s'
  | ORet s1 => s1 = s'
  | _ => False
  end.

Lemma pstep1_framed : forall i s s' a,
  pstep1 uo bo i s = Some s' -> framed (wplain i a) s s'.
Proof.
  intros i s s' [[xs m] g] H.
  destruct i; cbn [pstep1 with_stk] in H; cbn [wplain framed];
    repeat match type of H with
           | match ?x with _ => _ end = _ => destruct x; try discriminate H
           end;
    injection H as <-; cbn [cloc cmem cglo];
    (split; [| split]); try (intros; reflexivity); try (intro E; discriminate E).
  - intros y E. cbn [inb] in E. apply orb_false_iff in E. destruct E as [E _].
    unfold upd_loc. rewrite E. reflexivity.
  - intros y E. cbn [inb] in E. apply orb_false_iff in E. destruct E as [E _].
    unfold upd_loc. rewrite E. reflexivity.
Qed.

Lemma leave_outst : forall res outer ob s1,
  outst (leave res outer ob) s1 ->
  exists sb, outst ob sb /\ cloc s1 = cloc sb /\ cmem s1 = cmem sb /\ cglo s1 = cglo sb.
Proof.
  intros res outer ob s1 H.
  destruct ob as [sb | [|l] sb | sb | |]; cbn [leave] in H; unfold leave_at in H;
    try (destruct (arity res <=? length (cstk sb))%nat);
    cbn [outst] in H; try contradiction; subst s1;
    exists sb; cbn [outst with_stk cloc cmem cglo]; repeat split; reflexivity.
Qed.

(* A list's run, given the same of every shorter one. *)
Definition list_frame (f : nat) : Prop :=
  forall ns s t o, run uo bo O f ns s = (t, o) ->
  forall fw a a', wsum fw ns a = Some a' ->
  forall s', outst o s' -> framed a' s s'.

Definition node_frame_at (f : nat) : Prop :=
  forall n s t1 o1, node_run uo bo O (run uo bo O f) n s = (t1, o1) ->
  forall fw a a1, wnode (wsum fw) n a = Some a1 ->
  forall s1, outst o1 s1 -> framed a1 s s1.

Lemma node_frame_step : forall f, list_frame f -> node_frame_at f.
Proof.
  intros f P n s t1 o1 E1 fw a a1 W s1 Ho.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E1; cbn [wnode] in W.
  - (* not control *)
    injection W as <-. injection E1 as _ <-.
    destruct (pstep1 uo bo i s) as [s2|] eqn:Ei; cbn [outst] in Ho; [| contradiction].
    subst s2. exact (pstep1_framed i s s1 a Ei).
  - (* block *)
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb. injection E1 as _ <-.
    destruct (leave_outst res (cstk s) ob s1 Ho) as (sb & Hsb & El & Em & Eg).
    apply (framed_r a1 s s1 sb El Em Eg).
    apply (framed_l a1 s (with_stk s []) sb eq_refl eq_refl eq_refl).
    exact (P body _ t ob Eb fw a a1 W sb Hsb).
  - (* loop *)
    destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb.
    assert (Hbody : forall sb, outst ob sb -> framed a1 s sb).
    { intros sb Hsb. apply (framed_l a1 s (with_stk s []) sb eq_refl eq_refl eq_refl).
      exact (P body _ t ob Eb fw a a1 W sb Hsb). }
    assert (Hleave : forall t', ((pos, s) :: t, leave res (cstk s) ob) = (t', o1) -> framed a1 s s1).
    { intros t' E. injection E as _ <-.
      destruct (leave_outst res (cstk s) ob s1 Ho) as (sb & Hsb & El & Em & Eg).
      exact (framed_r a1 s s1 sb El Em Eg (Hbody sb Hsb)). }
    destruct ob as [sb | [|l] sb | sb | |]; try exact (Hleave _ E1).
    destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:Er.
    injection E1 as _ <-.
    apply (framed_trans a1 s sb s1 (Hbody sb eq_refl)).
    apply (framed_l a1 sb (with_stk sb (cstk s)) s1 eq_refl eq_refl eq_refl).
    (* the loop once more: the same list of one instruction *)
    assert (WL : wsum (S fw) [NLoop pos res body] a = Some a1).
    { rewrite wsum_cons_eq. cbn [wnode]. rewrite W.
      destruct fw as [|fw']; [discriminate W | reflexivity]. }
    exact (P _ _ t' o' Er (S fw) a a1 WL s1 Ho).
  - (* if *)
    destruct (wsum fw thn a) as [at1|] eqn:Wt; [| discriminate W].
    destruct (cstk s) as [|c st]; [injection E1 as _ <-; contradiction |].
    destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t ob] eqn:Eb.
    injection E1 as _ <-.
    destruct (leave_outst res st ob s1 Ho) as (sb & Hsb & El & Em & Eg).
    apply (framed_r a1 s s1 sb El Em Eg).
    apply (framed_l a1 s (with_stk s []) sb eq_refl eq_refl eq_refl).
    destruct (u32 c =? 0).
    + exact (P els _ t ob Eb fw at1 a1 W sb Hsb).
    + exact (framed_weaken at1 a1 _ sb (wsum_le _ _ _ _ W) (P thn _ t ob Eb fw a at1 Wt sb Hsb)).
  - (* br *)
    injection W as <-. injection E1 as _ <-. cbn [outst] in Ho. subst s1. apply framed_refl.
  - (* br_if *)
    injection W as <-.
    destruct (cstk s) as [|c st]; [injection E1 as _ <-; contradiction |].
    injection E1 as _ <-.
    destruct (u32 c =? 0); cbn [outst] in Ho; subst s1;
      exact (framed_r a s (with_stk s st) s eq_refl eq_refl eq_refl (framed_refl a s)).
  - (* br_table *)
    injection W as <-.
    destruct (cstk s) as [|c st]; [injection E1 as _ <-; contradiction |].
    injection E1 as _ <-. cbn [outst] in Ho. subst s1.
    exact (framed_r a s (with_stk s st) s eq_refl eq_refl eq_refl (framed_refl a s)).
  - (* return *)
    injection W as <-. injection E1 as _ <-. cbn [outst] in Ho. subst s1. apply framed_refl.
  - (* unreachable *)
    injection E1 as _ <-. contradiction.
  - (* a call *)
    injection W as <-. injection E1 as _ <-.
    destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction]. subst s1.
    destruct a as [[xs m] g]. cbn [framed fst snd cloc cmem cglo].
    repeat split; try (intros; reflexivity); intro E; discriminate E.
  - (* memory.size, memory.grow *)
    injection W as <-. injection E1 as _ <-.
    destruct (np <=? length (cstk s))%nat; cbn [outst] in Ho; [| contradiction]. subst s1.
    destruct a as [[xs m] g]. cbn [framed fst snd cloc cmem cglo].
    repeat split; try (intros; reflexivity).
    intro E. apply orb_false_iff in E. destruct E as [_ E]. rewrite E. reflexivity.
Qed.

Theorem frame : forall f, list_frame f.
Proof.
  induction f as [|f IH]; intros ns s t o Hr fw a a' W s' Ho; cbn [run] in Hr.
  - injection Hr as _ <-. contradiction.
  - destruct fw as [|fw]; [discriminate W |].
    destruct ns as [|n r].
    + injection Hr as _ <-. cbn [outst] in Ho. subst s'.
      rewrite wsum_nil_eq in W. injection W as <-. apply framed_refl.
    + rewrite wsum_cons_eq in W.
      destruct (wnode (wsum fw) n a) as [a1|] eqn:W1; [| discriminate W].
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      pose proof (node_frame_step f IH n s t1 o1 E1 fw a a1 W1) as Hn.
      pose proof (wsum_le _ _ _ _ W) as Hle.
      destruct o1 as [s2 | l s2 | s2 | |].
      * destruct (run uo bo O f r s2) as [t2 o2] eqn:E2. injection Hr as _ <-.
        apply (framed_trans a' s s2 s').
        -- exact (framed_weaken a1 a' s s2 Hle (Hn s2 eq_refl)).
        -- exact (IH r s2 t2 o2 E2 fw a1 a' W s' Ho).
      * injection Hr as _ <-. exact (framed_weaken a1 a' s s' Hle (Hn s' Ho)).
      * injection Hr as _ <-. exact (framed_weaken a1 a' s s' Hle (Hn s' Ho)).
      * injection Hr as _ <-. contradiction.
      * injection Hr as _ <-. contradiction.
Qed.

Corollary node_frame : forall f, node_frame_at f.
Proof. intro f. exact (node_frame_step f (frame f)). Qed.

(* ── what comes to a block's end leaves the block's values ── *)

Lemma firstn_len : forall (l : list Z) n, (n <= length l)%nat -> length (firstn n l) = n.
Proof.
  induction l as [|a r IH]; intros n H.
  - cbn [length] in H. assert (n = 0%nat) by lia. subst n. reflexivity.
  - destruct n as [|n]; [reflexivity |]. cbn [firstn length]. f_equal. apply IH.
    cbn [length] in H. lia.
Qed.

Lemma leave_stack : forall res outer ob s1,
  leave res outer ob = ONext s1 ->
  exists vals, length vals = arity res /\ cstk s1 = vals ++ outer.
Proof.
  intros res outer ob s1 H.
  destruct ob as [sb | [|l] sb | sb | |]; cbn [leave] in H; unfold leave_at in H;
    try discriminate H;
    (destruct (arity res <=? length (cstk sb))%nat eqn:E; [| discriminate H];
     injection H as <-; exists (firstn (arity res) (cstk sb));
     split; [apply firstn_len; apply Nat.leb_le; exact E | reflexivity]).
Qed.

Lemma loop_stack : forall f pos res body s t s1,
  node_run uo bo O (run uo bo O f) (NLoop pos res body) s = (t, ONext s1) ->
  exists vals, length vals = arity res /\ cstk s1 = vals ++ cstk s.
Proof.
  induction f as [|f IH]; intros pos res body s t s1 E; cbn [node_run] in E.
  - cbn [run] in E. cbn [leave] in E. discriminate E.
  - destruct (run uo bo O (S f) body (with_stk s [])) as [tb ob] eqn:Eb.
    destruct ob as [sb | [|l] sb | sb | |];
      [ injection E as _ E; exact (leave_stack res (cstk s) (ONext sb) s1 E)
      |
      | injection E as _ E; discriminate E
      | injection E as _ E; discriminate E
      | injection E as _ E; discriminate E
      | injection E as _ E; discriminate E ].
    cbn [run] in E.
    destruct (node_run uo bo O (run uo bo O f) (NLoop pos res body) (with_stk sb (cstk s))) as [t1 o1] eqn:E1.
    destruct o1 as [s2 | l s2 | s2 | |]; try (injection E as _ E; discriminate E).
    destruct (run uo bo O f [] s2) as [t2 o2] eqn:E2.
    cbv beta iota in E. injection E as _ E. subst o2.
    assert (E3 : s2 = s1).
    { destruct f as [|f']; cbn [run] in E2; congruence. }
    subst s2.
    exact (IH pos res body (with_stk sb (cstk s)) t1 s1 E1).
Qed.

Lemma block_stack : forall rec pos res body s t s1,
  node_run uo bo O rec (NBlock pos res body) s = (t, ONext s1) ->
  exists vals, length vals = arity res /\ cstk s1 = vals ++ cstk s.
Proof.
  intros rec pos res body s t s1 E. cbn [node_run] in E.
  destruct (rec body (with_stk s [])) as [tb ob]. injection E as _ E.
  exact (leave_stack res (cstk s) ob s1 E).
Qed.

(* An `if` takes its condition first. *)
Lemma if_stack : forall rec pos res he thn els s t s1,
  node_run uo bo O rec (NIf pos res he thn els) s = (t, ONext s1) ->
  exists c st vals, cstk s = c :: st /\ length vals = arity res /\ cstk s1 = vals ++ st.
Proof.
  intros rec pos res he thn els s t s1 E. cbn [node_run] in E.
  destruct (cstk s) as [|c st]; [injection E as _ E; discriminate E |].
  destruct (rec (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob]. injection E as _ E.
  destruct (leave_stack res st ob s1 E) as (vals & Hl & Hs).
  exists c, st, vals. split; [reflexivity |]. split; assumption.
Qed.

End Frame.

Print Assumptions frame.

(* ══ THE NUMBER OF CALLS MADE NEVER GOES DOWN ══════════════════════════ *)

(* A state carries the number of calls the run has made (`cev`): it is the
   number under which the next call's answer is looked up. Along a run it
   never goes down. So an event that has made fewer calls than another came
   before it: what `GuardPathAdequate.v` uses to say that the allocation a
   write is about was made BEFORE the write. *)

Section Order.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The events of a trace, in the order the run came to them: each has made
   at least as many calls as the one before it, the first at least `c`. *)
Fixpoint rising (c : nat) (t : trace) : Prop :=
  match t with
  | [] => True
  | e :: r => (c <= cev (snd e))%nat /\ rising (cev (snd e)) r
  end.

(* The number of calls made at the last event; `c` when there is none. *)
Fixpoint last_ev (c : nat) (t : trace) : nat :=
  match t with
  | [] => c
  | e :: r => last_ev (cev (snd e)) r
  end.

Lemma rising_last : forall t c, rising c t -> (c <= last_ev c t)%nat.
Proof.
  induction t as [|e r IH]; intros c H; cbn [rising last_ev] in *; [lia |].
  destruct H as [H1 H2]. specialize (IH _ H2). lia.
Qed.

Lemma rising_weaken : forall t c c', (c' <= c)%nat -> rising c t -> rising c' t.
Proof.
  destruct t as [|e r]; intros c c' Hle H; cbn [rising] in *; [exact I |].
  destruct H as [H1 H2]. split; [lia | exact H2].
Qed.

Lemma last_ev_mono : forall t c c', (c' <= c)%nat -> (last_ev c' t <= last_ev c t)%nat.
Proof. destruct t as [|e r]; intros c c' Hle; cbn [last_ev]; lia. Qed.

Lemma last_ev_app : forall t1 t2 c, last_ev c (t1 ++ t2) = last_ev (last_ev c t1) t2.
Proof.
  induction t1 as [|e r IH]; intros t2 c; cbn [app last_ev]; [reflexivity | apply IH].
Qed.

Lemma rising_app : forall t1 t2 c,
  rising c t1 -> rising (last_ev c t1) t2 -> rising c (t1 ++ t2).
Proof.
  induction t1 as [|e r IH]; intros t2 c H1 H2; cbn [app rising last_ev] in *; [exact H2 |].
  destruct H1 as [Ha Hb]. split; [exact Ha | exact (IH t2 _ Hb H2)].
Qed.

Lemma rising_in : forall t c q y, rising c t -> In (q, y) t -> (c <= cev y)%nat.
Proof.
  induction t as [|e r IH]; intros c q y H Hin; [destruct Hin |].
  cbn [rising] in H. destruct H as [H1 H2]. destruct Hin as [E | Hin].
  - subst e. exact H1.
  - specialize (IH _ q y H2 Hin). lia.
Qed.

Lemma rising_after : forall ta c q y tb, rising c (ta ++ (q, y) :: tb) -> rising (cev y) tb.
Proof.
  induction ta as [|e r IH]; intros c q y tb H; cbn [app rising] in H.
  - destruct H as [_ H]. exact H.
  - destruct H as [_ H]. exact (IH _ q y tb H).
Qed.

Lemma pstep1_cev : forall i s s', pstep1 uo bo i s = Some s' -> cev s' = cev s.
Proof.
  intros i s s' H.
  destruct i; cbn [pstep1 with_stk] in H;
    repeat match type of H with
           | context [match cstk s with _ => _ end] => destruct (cstk s) as [|? ?]
           | context [match ?l with [] => _ | _ :: _ => _ end] => destruct l as [|? ?]
           end;
    try discriminate H; injection H as <-; reflexivity.
Qed.

Lemma leave_cev : forall res outer ob s1,
  outst (leave res outer ob) s1 -> exists sb, outst ob sb /\ cev s1 = cev sb.
Proof.
  intros res outer ob s1 H.
  destruct ob as [sb | [|l] sb | sb | |]; cbn [leave] in H; unfold leave_at in H;
    try (destruct (arity res <=? length (cstk sb))%nat);
    cbn [outst] in H; try contradiction; subst s1;
    exists sb; cbn [outst with_stk cev]; split; reflexivity.
Qed.

(* The state a list ends in has made at least `c` calls. *)
Definition ends_up (c : nat) (o : outcome) : Prop := forall s', outst o s' -> (c <= cev s')%nat.

Definition list_rises (f : nat) : Prop :=
  forall ns s t o, run uo bo O f ns s = (t, o) ->
  rising (cev s) t /\ ends_up (last_ev (cev s) t) o.

Definition node_rises (f : nat) : Prop :=
  forall n s t o, node_run uo bo O (run uo bo O f) n s = (t, o) ->
  rising (cev s) t /\ ends_up (last_ev (cev s) t) o.

Lemma one_rises : forall pos (s : cst) o,
  ends_up (cev s) o -> rising (cev s) [(pos, s)] /\ ends_up (last_ev (cev s) [(pos, s)]) o.
Proof.
  intros pos s o H. cbn [rising last_ev snd]. split; [split; [lia | exact I] | exact H].
Qed.

Lemma block_rises : forall pos (s : cst) tb ob res outer,
  rising (cev s) tb -> ends_up (last_ev (cev s) tb) ob ->
  rising (cev s) ((pos, s) :: tb) /\ ends_up (last_ev (cev s) ((pos, s) :: tb)) (leave res outer ob).
Proof.
  intros pos s tb ob res outer Hr He. cbn [rising last_ev snd].
  split; [split; [lia | exact Hr] |].
  intros s' Hs'. destruct (leave_cev res outer ob s' Hs') as (sb & Hsb & Ec). rewrite Ec. exact (He sb Hsb).
Qed.

Lemma node_rises_step : forall f, list_rises f -> node_rises f.
Proof.
  intros f IH n s t o E.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [node_run] in E.
  - injection E as <- <-. apply one_rises. intros s' Hs'.
    destruct (pstep1 uo bo i s) as [s1|] eqn:Ei; cbn [outst] in Hs'; [| contradiction].
    subst s1. rewrite (pstep1_cev i s s' Ei). lia.
  - destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb. injection E as <- <-.
    destruct (IH body (with_stk s []) tb ob Eb) as [Hr He].
    exact (block_rises pos s tb ob res (cstk s) Hr He).
  - destruct (run uo bo O f body (with_stk s [])) as [tb ob] eqn:Eb.
    destruct (IH body (with_stk s []) tb ob Eb) as [Hr He]. cbn [with_stk cev] in Hr, He.
    destruct ob as [sb | [|l] sb | sb | |];
      try (injection E as <- <-; exact (block_rises pos s tb _ res (cstk s) Hr He)).
    destruct (run uo bo O f [NLoop pos res body] (with_stk sb (cstk s))) as [t' o'] eqn:Er.
    injection E as <- <-.
    destruct (IH _ _ t' o' Er) as [Hr' He']. cbn [with_stk cev] in Hr', He'.
    assert (Hsb : (last_ev (cev s) tb <= cev sb)%nat) by (apply He; reflexivity).
    cbn [rising last_ev snd]. rewrite last_ev_app. split.
    + split; [lia |]. apply rising_app; [exact Hr |]. exact (rising_weaken t' _ _ Hsb Hr').
    + intros s' Hs'. specialize (He' s' Hs').
      pose proof (last_ev_mono t' _ _ Hsb). lia.
  - destruct (cstk s) as [|c st].
    + injection E as <- <-. apply one_rises. intros s' [].
    + destruct (run uo bo O f (if u32 c =? 0 then els else thn) (with_stk s [])) as [tb ob] eqn:Eb.
      injection E as <- <-.
      destruct (IH _ (with_stk s []) tb ob Eb) as [Hr He].
      exact (block_rises pos s tb ob res st Hr He).
  - injection E as <- <-. apply one_rises. intros s' Hs'. cbn [outst] in Hs'. subst s'. lia.
  - destruct (cstk s) as [|c st]; injection E as <- <-; apply one_rises; intros s' Hs'.
    + destruct Hs'.
    + destruct (u32 c =? 0); cbn [outst] in Hs'; subst s'; cbn [with_stk cev]; lia.
  - destruct (cstk s) as [|c st]; injection E as <- <-; apply one_rises; intros s' Hs'.
    + destruct Hs'.
    + cbn [outst] in Hs'. subst s'. cbn [with_stk cev]. lia.
  - injection E as <- <-. apply one_rises. intros s' Hs'. cbn [outst] in Hs'. subst s'. lia.
  - injection E as <- <-. apply one_rises. intros s' [].
  - injection E as <- <-. apply one_rises. intros s' Hs'.
    destruct (np <=? length (cstk s))%nat; cbn [outst] in Hs'; [| contradiction]. subst s'. cbn [cev]. lia.
  - injection E as <- <-. apply one_rises. intros s' Hs'.
    destruct (np <=? length (cstk s))%nat; cbn [outst] in Hs'; [| contradiction]. subst s'. cbn [cev]. lia.
Qed.

Theorem rises : forall f, list_rises f.
Proof.
  induction f as [|f IH]; intros ns s t o E; cbn [run] in E.
  - injection E as <- <-. split; [exact I | intros s' []].
  - destruct ns as [|n r].
    + injection E as <- <-. cbn [rising last_ev]. split; [exact I |].
      intros s' Hs'. cbn [outst] in Hs'. subst s'. lia.
    + destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      destruct (node_rises_step f IH n s t1 o1 E1) as [Hr1 He1].
      destruct o1 as [s1 | l s1 | s1 | |]; try (injection E as <- <-; split; assumption).
      destruct (run uo bo O f r s1) as [t2 o2] eqn:E2. injection E as <- <-.
      destruct (IH r s1 t2 o2 E2) as [Hr2 He2].
      assert (Hs1 : (last_ev (cev s) t1 <= cev s1)%nat) by (apply He1; reflexivity).
      rewrite last_ev_app. split.
      * apply rising_app; [exact Hr1 |]. exact (rising_weaken t2 _ _ Hs1 Hr2).
      * intros s' Hs'. specialize (He2 s' Hs'). pose proof (last_ev_mono t2 _ _ Hs1). lia.
Qed.

(* In a run, an event has made at least as many calls as every event before
   it and as the state the run started in; and the state the run ends in, at
   least as many as every event. *)
Theorem run_calls_rise : forall fuel ns s tr o,
  run uo bo O fuel ns s = (tr, o) ->
  (forall q y, In (q, y) tr -> (cev s <= cev y)%nat)
  /\ (forall ta q y tb, tr = ta ++ (q, y) :: tb ->
        forall q' y', In (q', y') tb -> (cev y <= cev y')%nat)
  /\ (forall s', outst o s' -> (cev s <= cev s')%nat)
  /\ (forall q y s', In (q, y) tr -> outst o s' -> (cev y <= cev s')%nat).
Proof.
  intros fuel ns s tr o E. destruct (rises fuel ns s tr o E) as [Hr He].
  split; [| split; [| split]].
  - intros q y Hin. exact (rising_in tr _ q y Hr Hin).
  - intros ta q y tb -> q' y' Hin.
    exact (rising_in tb _ q' y' (rising_after ta _ q y tb Hr) Hin).
  - intros s' Hs'. specialize (He s' Hs'). pose proof (rising_last tr _ Hr). lia.
  - intros q y s' Hin Hs'. specialize (He s' Hs').
    destruct (in_split _ _ Hin) as (ta & tb & ->).
    rewrite last_ev_app in He. cbn [last_ev snd] in He.
    pose proof (rising_last tb _ (rising_after ta _ q y tb Hr)). lia.
Qed.

(* The same of one instruction: its events and the state it ends in have
   made at least as many calls as the state it was come to in. *)
Corollary node_calls_rise : forall f n s t o,
  node_run uo bo O (run uo bo O f) n s = (t, o) ->
  (forall q y, In (q, y) t -> (cev s <= cev y)%nat)
  /\ (forall s', outst o s' -> (cev s <= cev s')%nat).
Proof.
  intros f n s t o E. destruct (node_rises_step f (rises f) n s t o E) as [Hr He].
  split.
  - intros q y Hin. exact (rising_in t _ q y Hr Hin).
  - intros s' Hs'. specialize (He s' Hs'). pose proof (rising_last t _ Hr). lia.
Qed.

End Order.

Print Assumptions run_calls_rise.
