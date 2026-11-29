(* Almide trust spine — two calls that no run goes through together.

   GuardRelease.v's rule lets two release calls take ONE recorded event when
   they are `apart`: in the two arms of one `if`, or the earlier one on a way
   out of the function that is left before the later one. That was a walk
   over the body's bytes with no theorem of its own, and the reason it is
   right ("no run goes through both") was prose. Read on the bytes alone it
   was once wrong: two releases on ONE way out, the second standing before
   the instruction that leaves, were let share an event.

   Here the same question is asked of the function's TREE (GuardWasmRef.v's
   `parse_body`) and answered with a theorem about the reference run:

     `apart_l`      the tree says `p` and `q` are apart, and how: by a way
                    out (`true`) or by the two arms of an `if` (`false`), and
                    the heads of the loops that hold both;

     `apart_run`    then in EVERY run of the tree, between a time the run is
                    at one of the two and a later time it is at the other,
                    the run comes to the head of one of those loops: the two
                    are passed in different turns of a loop that holds both;

     `apart_never`  with no such loop, no run comes to both.

   A way out is not taken inside a loop that holds both calls (the answer is
   then "not apart"), as in the frozen rule.

   What it does NOT say. That the two calls release the same thing: each is
   handed what its own certificate says, in the state it is come to. That
   the record's one event is one release a turn of the loop: the record is
   read by GuardRelease.v as a list of names. The reference run is this
   development's own definition (GuardWasmRef.v). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef.
Import ListNotations.

Definition inp (p : nat) (l : list nat) : bool := existsb (Nat.eqb p) l.

Lemma inp_in : forall p l, inp p l = true -> In p l.
Proof.
  intros p l H. unfold inp in H. apply existsb_exists in H.
  destruct H as (x & Hx & He). apply Nat.eqb_eq in He. subst x. exact Hx.
Qed.

Lemma in_inp : forall p l, In p l -> inp p l = true.
Proof.
  intros p l H. unfold inp. apply existsb_exists. exists p. split; [exact H | apply Nat.eqb_refl].
Qed.

Lemma inp_false : forall p l, inp p l = false -> ~ In p l.
Proof.
  intros p l H Hin. rewrite (in_inp p l Hin) in H. discriminate H.
Qed.

(* One instruction that goes on to the next one, or traps. *)
Definition simple (n : node) : bool :=
  match n with
  | NPlain _ _ | NCall _ _ _ _ | NOther _ _ _ _ => true
  | _ => false
  end.

(* The instructions of `ns`, one after the other with no other way, come to
   `return` or `unreachable`; none of them stands at `q`. *)
Fixpoint way_out (ns : list node) (q : nat) : bool :=
  match ns with
  | [] => false
  | n :: r =>
      negb (Nat.eqb (npos n) q)
      && match n with
         | NReturn _ | NUnreachable _ => true
         | _ => simple n && way_out r q
         end
  end.

(* Every run of `ns` (of `n`) that comes to `e` leaves the function there:
   `e` is an instruction of a list whose next ones are a way out. *)
Fixpoint dies_l (k : nat) (ns : list node) (e : nat) : bool :=
  match k with
  | O => false
  | S k' =>
      match ns with
      | [] => false
      | n :: r =>
          if inp e (poss1 n) then
            (if Nat.eqb (npos n) e then simple n && way_out r e else dies_n k' n e)
          else dies_l k' r e
      end
  end
with dies_n (k : nat) (n : node) (e : nat) : bool :=
  match k with
  | O => false
  | S k' =>
      match n with
      | NBlock _ _ body => dies_l k' body e
      | NLoop _ _ body => dies_l k' body e
      | NIf _ _ _ thn els => if inp e (poss thn) then dies_l k' thn e else dies_l k' els e
      | _ => false
      end
  end.

(* `e` stands in `n`, `other` in the list `r` after it: a run that comes to
   `e` does not come to `other`. *)
Definition leaves_before (k : nat) (n : node) (r : list node) (e other : nat) : bool :=
  if Nat.eqb (npos n) e then simple n && way_out r other else dies_n k n e.

(* `Some (w, L)`: `p` and `q` are apart. `w`: by a way out (else by the two
   arms of an `if`). `L`: the heads of the loops that hold both. *)
Fixpoint apart_l (k : nat) (ns : list node) (p q : nat) : option (bool * list nat) :=
  match k with
  | O => None
  | S k' =>
      match ns with
      | [] => None
      | n :: r =>
          if inp p (poss1 n) && inp q (poss1 n) then apart_n k' n p q
          else if inp p (poss1 n) then
            (if leaves_before k' n r p q then Some (true, []) else None)
          else if inp q (poss1 n) then
            (if leaves_before k' n r q p then Some (true, []) else None)
          else apart_l k' r p q
      end
  end
with apart_n (k : nat) (n : node) (p q : nat) : option (bool * list nat) :=
  match k with
  | O => None
  | S k' =>
      if Nat.eqb (npos n) p || Nat.eqb (npos n) q then None
      else
        match n with
        | NBlock _ _ body => apart_l k' body p q
        | NLoop pos _ body =>
            match apart_l k' body p q with
            | Some (false, L) => Some (false, pos :: L)
            | _ => None
            end
        | NIf _ _ _ thn els =>
            if inp p (poss thn) && inp q (poss thn) then apart_l k' thn p q
            else if inp p (poss els) && inp q (poss els) then apart_l k' els p q
            else if (inp p (poss thn) && inp q (poss els)) || (inp q (poss thn) && inp p (poss els))
            then Some (false, [])
            else None
        | _ => None
        end
  end.

(* ── reading a trace: has the run been at `p` or at `q` since it was last at
   the head of a loop of `L`? ──

   `st`: `Some true` after `p`, `Some false` after `q`, `None` after a head
   (and at the start). `None` as the answer: the run came to one of the two
   after the other with no head between. *)
Fixpoint scan (L : list nat) (p q : nat) (st : option bool) (tr : trace) : option (option bool) :=
  match tr with
  | [] => Some st
  | (e, _) :: r =>
      if Nat.eqb e p then
        match st with
        | Some false => None
        | _ => scan L p q (Some true) r
        end
      else if Nat.eqb e q then
        match st with
        | Some true => None
        | _ => scan L p q (Some false) r
        end
      else if inp e L then scan L p q None r
      else scan L p q st r
  end.

Lemma scan_app : forall L p q a b st,
  scan L p q st (a ++ b)
  = match scan L p q st a with
    | Some st' => scan L p q st' b
    | None => None
    end.
Proof.
  intros L p q a. induction a as [|[e x] a IH]; intros b st; cbn [app scan]; [reflexivity |].
  destruct (Nat.eqb e p).
  - destruct st as [[|]|]; try reflexivity; apply IH.
  - destruct (Nat.eqb e q).
    + destruct st as [[|]|]; try reflexivity; apply IH.
    + destruct (inp e L); apply IH.
Qed.

(* A trace with neither: the reading goes on, and from the start it stays at
   the start. *)
Lemma scan_free : forall L p q tr st,
  (forall x, ~ In (p, x) tr) -> (forall x, ~ In (q, x) tr) ->
  exists st', scan L p q st tr = Some st' /\ (st = None -> st' = None).
Proof.
  intros L p q tr. induction tr as [|[e x] tr IH]; intros st Hp Hq; cbn [scan].
  - exists st. split; [reflexivity | auto].
  - destruct (Nat.eqb e p) eqn:Ep.
    { apply Nat.eqb_eq in Ep. subst e. exfalso. apply (Hp x). left. reflexivity. }
    destruct (Nat.eqb e q) eqn:Eq.
    { apply Nat.eqb_eq in Eq. subst e. exfalso. apply (Hq x). left. reflexivity. }
    assert (Hp' : forall y, ~ In (p, y) tr) by (intros y Hy; apply (Hp y); right; exact Hy).
    assert (Hq' : forall y, ~ In (q, y) tr) by (intros y Hy; apply (Hq y); right; exact Hy).
    destruct (inp e L).
    + destruct (IH None Hp' Hq') as (st' & H1 & H2). exists st'. split; [exact H1 | intros _; apply H2; reflexivity].
    + exact (IH st Hp' Hq').
Qed.

(* A trace without `q` read from a state that is not "after `q`": the
   reading goes on. *)
Lemma scan_no_q : forall L p q tr st,
  (forall x, ~ In (q, x) tr) -> st <> Some false ->
  scan L p q st tr <> None.
Proof.
  intros L p q tr. induction tr as [|[e x] tr IH]; intros st Hq Hst; cbn [scan]; [discriminate |].
  assert (Hq' : forall y, ~ In (q, y) tr) by (intros y Hy; apply (Hq y); right; exact Hy).
  destruct (Nat.eqb e p).
  - destruct st as [[|]|]; try (apply IH; [exact Hq' | discriminate]). exfalso. apply Hst. reflexivity.
  - destruct (Nat.eqb e q) eqn:Eq.
    { apply Nat.eqb_eq in Eq. subst e. exfalso. apply (Hq x). left. reflexivity. }
    destruct (inp e L); apply IH; try exact Hq'; try exact Hst; discriminate.
Qed.

Lemma scan_no_p : forall L p q tr st,
  (forall x, ~ In (p, x) tr) -> st <> Some true ->
  scan L p q st tr <> None.
Proof.
  intros L p q tr. induction tr as [|[e x] tr IH]; intros st Hp Hst; cbn [scan]; [discriminate |].
  assert (Hp' : forall y, ~ In (p, y) tr) by (intros y Hy; apply (Hp y); right; exact Hy).
  destruct (Nat.eqb e p) eqn:Ep.
  { apply Nat.eqb_eq in Ep. subst e. exfalso. apply (Hp x). left. reflexivity. }
  destruct (Nat.eqb e q).
  - destruct st as [[|]|]; try (apply IH; [exact Hp' | discriminate]). exfalso. apply Hst. reflexivity.
  - destruct (inp e L); apply IH; try exact Hp'; try exact Hst; discriminate.
Qed.

(* A run that does not come to both. *)
Lemma scan_not_both : forall L p q tr,
  ~ ((exists x, In (p, x) tr) /\ (exists y, In (q, y) tr)) ->
  scan L p q None tr <> None.
Proof.
  intros L p q tr H.
  destruct (in_dec Nat.eq_dec q (map fst tr)) as [Hq | Hq].
  - apply scan_no_p; [| discriminate].
    intros x Hx. apply H. split; [exists x; exact Hx |].
    apply in_map_iff in Hq. destruct Hq as ([e y] & He & Hy). cbn [fst] in He. subst e. exists y. exact Hy.
  - apply scan_no_q; [| discriminate].
    intros y Hy. apply Hq. apply in_map_iff. exists (q, y). split; [reflexivity | exact Hy].
Qed.

(* More heads: the reading still goes on. `le_st a b`: `a` knows no more
   than `b`. *)
Definition le_st (a b : option bool) : Prop := a = None \/ a = b.

Lemma scan_mono : forall L L' p q tr st st',
  (forall h, In h L -> In h L') -> le_st st' st ->
  scan L p q st tr <> None -> scan L' p q st' tr <> None.
Proof.
  intros L L' p q tr. induction tr as [|[e x] tr IH]; intros st st' Hi Hle H; cbn [scan] in *; [discriminate |].
  destruct (Nat.eqb e p).
  - destruct st as [[|]|].
    + destruct Hle as [-> | ->]; apply (IH (Some true)); try exact Hi; try exact H; right; reflexivity.
    + exfalso. apply H. reflexivity.
    + destruct Hle as [-> | ->]; apply (IH (Some true)); try exact Hi; try exact H; right; reflexivity.
  - destruct (Nat.eqb e q).
    + destruct st as [[|]|].
      * exfalso. apply H. reflexivity.
      * destruct Hle as [-> | ->]; apply (IH (Some false)); try exact Hi; try exact H; right; reflexivity.
      * destruct Hle as [-> | ->]; apply (IH (Some false)); try exact Hi; try exact H; right; reflexivity.
    + destruct (inp e L) eqn:El.
      * rewrite (in_inp e L' (Hi e (inp_in e L El))).
        apply (IH None); [exact Hi | left; reflexivity | exact H].
      * destruct (inp e L').
        -- apply (IH st); [exact Hi | left; reflexivity | exact H].
        -- apply (IH st); [exact Hi | exact Hle | exact H].
Qed.

(* A trace that starts at a head is read from the start whatever came
   before. *)
Lemma scan_head : forall L p q h z r st,
  In h L -> h <> p -> h <> q ->
  scan L p q st ((h, z) :: r) = scan L p q None r.
Proof.
  intros L p q h z r st Hh Hp Hq. cbn [scan].
  destruct (Nat.eqb h p) eqn:Ep; [apply Nat.eqb_eq in Ep; contradiction |].
  destruct (Nat.eqb h q) eqn:Eq; [apply Nat.eqb_eq in Eq; contradiction |].
  rewrite (in_inp h L Hh). reflexivity.
Qed.

(* An event that is neither is read past. *)
Lemma scan_skip : forall L p q e z r,
  e <> p -> e <> q ->
  scan L p q None ((e, z) :: r) = scan L p q None r.
Proof.
  intros L p q e z r Hp Hq. cbn [scan].
  destruct (Nat.eqb e p) eqn:Ep; [apply Nat.eqb_eq in Ep; contradiction |].
  destruct (Nat.eqb e q) eqn:Eq; [apply Nat.eqb_eq in Eq; contradiction |].
  destruct (inp e L); reflexivity.
Qed.

(* ── what the reading says, in plain terms ── *)

Lemma scan_after_p : forall L p q t2 y t3,
  p <> q ->
  scan L p q (Some true) (t2 ++ (q, y) :: t3) <> None ->
  exists h z, In h L /\ In (h, z) t2.
Proof.
  intros L p q t2 y t3 Hpq. induction t2 as [|[e x] t2 IH]; intros H; cbn [app scan] in H.
  - destruct (Nat.eqb q p) eqn:E; [apply Nat.eqb_eq in E; subst q; contradiction |].
    rewrite Nat.eqb_refl in H. exfalso. apply H. reflexivity.
  - destruct (Nat.eqb e p).
    + destruct (IH H) as (h & z & Hh & Hz). exists h, z. split; [exact Hh | right; exact Hz].
    + destruct (Nat.eqb e q).
      * exfalso. apply H. reflexivity.
      * destruct (inp e L) eqn:El.
        -- exists e, x. split; [exact (inp_in e L El) | left; reflexivity].
        -- destruct (IH H) as (h & z & Hh & Hz). exists h, z. split; [exact Hh | right; exact Hz].
Qed.

Lemma scan_after_q : forall L p q t2 y t3,
  p <> q ->
  scan L p q (Some false) (t2 ++ (p, y) :: t3) <> None ->
  exists h z, In h L /\ In (h, z) t2.
Proof.
  intros L p q t2 y t3 Hpq. induction t2 as [|[e x] t2 IH]; intros H; cbn [app scan] in H.
  - rewrite Nat.eqb_refl in H. exfalso. apply H. reflexivity.
  - destruct (Nat.eqb e p).
    + exfalso. apply H. reflexivity.
    + destruct (Nat.eqb e q).
      * destruct (IH H) as (h & z & Hh & Hz). exists h, z. split; [exact Hh | right; exact Hz].
      * destruct (inp e L) eqn:El.
        -- exists e, x. split; [exact (inp_in e L El) | left; reflexivity].
        -- destruct (IH H) as (h & z & Hh & Hz). exists h, z. split; [exact Hh | right; exact Hz].
Qed.

(* Between a time the run is at one of the two and a later time it is at the
   other, it is at a head of `L`. *)
Lemma scan_says : forall L p q tr,
  p <> q ->
  scan L p q None tr <> None ->
  forall t1 e1 x t2 e2 y t3,
    tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
    (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
    exists h z, In h L /\ In (h, z) t2.
Proof.
  intros L p q tr Hpq H t1 e1 x t2 e2 y t3 -> Hor.
  rewrite scan_app in H.
  destruct (scan L p q None t1) as [st1|] eqn:E1; [| exfalso; apply H; reflexivity].
  destruct Hor as [[-> ->] | [-> ->]]; cbn [scan] in H.
  - rewrite Nat.eqb_refl in H.
    destruct st1 as [[|]|]; try (exact (scan_after_p L p q t2 y t3 Hpq H)).
    exfalso. apply H. reflexivity.
  - destruct (Nat.eqb q p) eqn:E; [apply Nat.eqb_eq in E; subst q; contradiction |].
    rewrite Nat.eqb_refl in H.
    destruct st1 as [[|]|]; try (exact (scan_after_q L p q t2 y t3 Hpq H)).
    exfalso. apply H. reflexivity.
Qed.

(* With no head at all: the run is not at both. *)
Lemma scan_nil_never : forall p q tr,
  p <> q ->
  scan [] p q None tr <> None ->
  forall x y, In (p, x) tr -> In (q, y) tr -> False.
Proof.
  intros p q tr Hpq H x y Hp Hq.
  apply in_split in Hp. destruct Hp as (a & b & ->).
  apply in_app_or in Hq. destruct Hq as [Hq | Hq].
  - apply in_split in Hq. destruct Hq as (a1 & a2 & ->).
    rewrite <- app_assoc in H. cbn [app] in H.
    destruct (scan_says [] p q _ Hpq H a1 q y a2 p x b eq_refl (or_intror (conj eq_refl eq_refl)))
      as (h & z & Hh & _). destruct Hh.
  - destruct Hq as [Hq | Hq]; [injection Hq as E _; apply Hpq; exact E |].
    apply in_split in Hq. destruct Hq as (b1 & b2 & ->).
    destruct (scan_says [] p q _ Hpq H a p x b1 q y b2 eq_refl (or_introl (conj eq_refl eq_refl)))
      as (h & z & Hh & _). destruct Hh.
Qed.

(* ══ THE RUN ═══════════════════════════════════════════════════════════ *)

Section Apart.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable Or : orc.

(* The function is left: nothing of it runs after. *)
Definition dead (o : outcome) : Prop :=
  match o with
  | ORet _ | OTrap | OFuel => True
  | _ => False
  end.

Lemma leave_dead : forall res outer o, dead o -> leave res outer o = o.
Proof.
  intros res outer o H. destruct o as [s | l s | s | |]; cbn [dead] in H; try contradiction; reflexivity.
Qed.

Lemma simple_run : forall rec n s t o,
  simple n = true ->
  node_run uo bo Or rec n s = (t, o) ->
  t = [(npos n, s)] /\ (o = OTrap \/ exists s', o = ONext s').
Proof.
  intros rec n s t o Hs E.
  destruct n; cbn [simple] in Hs; try discriminate Hs; cbn [node_run npos] in *;
    injection E as <- <-; (split; [reflexivity |]).
  - destruct (pstep1 uo bo _ s); [right; eexists; reflexivity | left; reflexivity].
  - destruct (_ <=? length (cstk s))%nat; [right; eexists; reflexivity | left; reflexivity].
  - destruct (_ <=? length (cstk s))%nat; [right; eexists; reflexivity | left; reflexivity].
Qed.

Lemma poss_cons : forall n r, poss (n :: r) = poss1 n ++ poss r.
Proof. intros n r. reflexivity. Qed.

(* A way out: the run of the list leaves the function, and is not at `q`. *)
Lemma way_out_run : forall r q,
  way_out r q = true ->
  forall f s tr o, run uo bo Or f r s = (tr, o) -> dead o /\ forall y, ~ In (q, y) tr.
Proof.
  induction r as [|n r IH]; intros q H f s tr o Hr; [discriminate H |].
  cbn [way_out] in H. apply andb_prop in H. destruct H as [Hq H].
  apply negb_true_iff in Hq. apply Nat.eqb_neq in Hq.
  destruct f as [|f]; cbn [run] in Hr.
  { injection Hr as <- <-. split; [exact I | intros y []]. }
  destruct (node_run uo bo Or (run uo bo Or f) n s) as [t1 o1] eqn:E1.
  assert (Hexit : forall pos, npos n = pos -> t1 = [(pos, s)] -> dead o1 -> dead o /\ forall y, ~ In (q, y) tr).
  { intros pos Hpos -> Hd.
    destruct o1 as [s' | l s' | s' | |]; cbn [dead] in Hd; try contradiction;
      injection Hr as <- <-; (split; [exact I |]);
      intros y [Hy | []]; injection Hy as Hy _; apply Hq; rewrite Hpos; exact Hy. }
  destruct n; cbn [npos] in *;
    try (cbn [node_run] in E1; injection E1 as <- <-; apply (Hexit _ eq_refl eq_refl); exact I);
    try (cbn [simple andb] in H; discriminate H).
  all: cbn [simple andb] in H;
    match type of E1 with
    | node_run _ _ _ _ ?n _ = _ =>
        destruct (simple_run _ n s t1 o1 eq_refl E1) as (Ht & Ho)
    end; cbn [npos] in Ht; subst t1;
    destruct Ho as [-> | (s' & ->)];
    [ injection Hr as <- <-; split; [exact I |];
      intros y [Hy | []]; injection Hy as Hy _; apply Hq; exact Hy
    | destruct (run uo bo Or f r s') as [t2 o2] eqn:E2; injection Hr as <- <-;
      destruct (IH q H f s' t2 o2 E2) as (Hd & Hn); split; [exact Hd |];
      intros y [Hy | Hy]; [injection Hy as Hy _; apply Hq; exact Hy | exact (Hn y Hy)] ].
Qed.

Lemma dies_l_in : forall k ns e, dies_l k ns e = true -> In e (poss ns).
Proof.
  induction k as [|k IH]; intros ns e H; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |]. cbn [dies_l] in H.
  rewrite poss_cons. apply in_or_app.
  destruct (inp e (poss1 n)) eqn:Ein.
  - left. exact (inp_in _ _ Ein).
  - right. exact (IH r e H).
Qed.

Definition Dl (f : nat) : Prop :=
  forall k ns e, dies_l k ns e = true -> NoDup (poss ns) ->
    forall s tr o x, run uo bo Or f ns s = (tr, o) -> In (e, x) tr -> dead o.

Definition Dn (f : nat) : Prop :=
  forall k n e, dies_n k n e = true -> NoDup (poss1 n) ->
    forall s t o x, node_run uo bo Or (run uo bo Or f) n s = (t, o) -> In (e, x) t -> dead o.

Lemma dies_node : forall f, Dl f -> Dn f.
Proof.
  intros f Hl k n e H Hnd s t o x E Hin.
  destruct k as [|k]; [discriminate H |].
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbn [dies_n] in H; try discriminate H; cbn [node_run] in E; cbn [poss1] in Hnd.
  - (* block *)
    destruct (run uo bo Or f body (with_stk s [])) as [t0 o0] eqn:E0. injection E as <- <-.
    pose proof (dies_l_in k body e H) as Hb.
    inversion Hnd as [|a l0 Hni Hnb]; subst.
    destruct Hin as [Hin | Hin]; [injection Hin as -> _; contradiction |].
    pose proof (Hl k body e H Hnb _ _ _ _ E0 Hin) as Hd.
    rewrite (leave_dead _ _ _ Hd). exact Hd.
  - (* loop *)
    destruct (run uo bo Or f body (with_stk s [])) as [t0 o0] eqn:E0.
    pose proof (dies_l_in k body e H) as Hb.
    inversion Hnd as [|a l0 Hni Hnb]; subst.
    assert (Hne : pos <> e) by (intros ->; contradiction).
    assert (H0 : In (e, x) t0 -> dead o0) by (intros Hi; exact (Hl k body e H Hnb _ _ _ _ E0 Hi)).
    assert (Hplain : forall t' , ((pos, s) :: t0, leave res (cstk s) o0) = (t', o) -> In (e, x) t' -> dead o).
    { intros t' Et Hi. injection Et as <- <-.
      destruct Hi as [Hi | Hi]; [injection Hi as Hi _; contradiction |].
      pose proof (H0 Hi) as Hd. rewrite (leave_dead _ _ _ Hd). exact Hd. }
    destruct o0 as [s' | l s' | s' | |]; try (exact (Hplain _ E Hin)).
    destruct l as [|l]; [| exact (Hplain _ E Hin)].
    destruct (run uo bo Or f [NLoop pos res body] (with_stk s' (cstk s))) as [t' o'] eqn:E'.
    injection E as <- <-.
    destruct Hin as [Hin | Hin]; [injection Hin as Hi _; contradiction |].
    apply in_app_or in Hin. destruct Hin as [Hin | Hin]; [destruct (H0 Hin) |].
    apply (Hl (S (S k)) [NLoop pos res body] e) with (s := with_stk s' (cstk s)) (tr := t') (x := x);
      [| | exact E' | exact Hin].
    + cbn [dies_l poss1 npos].
      rewrite (in_inp e (pos :: flat_map poss1 body) (or_intror Hb)).
      destruct (Nat.eqb pos e) eqn:Ee; [apply Nat.eqb_eq in Ee; contradiction |].
      cbn [dies_n]. exact H.
    + rewrite poss_cons. cbn [poss flat_map poss1]. rewrite app_nil_r. constructor; assumption.
  - (* if *)
    inversion Hnd as [|a l0 Hni Hnb]; subst.
    assert (Hne : pos <> e).
    { intros ->. apply Hni. apply in_or_app.
      destruct (inp e (poss thn)) eqn:Et; [left; exact (inp_in _ _ Et) | right; exact (dies_l_in k els e H)]. }
    destruct (cstk s) as [|c st]; [injection E as <- <-; exact I |].
    destruct (run uo bo Or f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t0 o0] eqn:E0.
    injection E as <- <-.
    destruct Hin as [Hin | Hin]; [injection Hin as Hi _; contradiction |].
    pose proof (trace_poss uo bo Or f _ _ _ _ E0 e x Hin) as Hp.
    assert (Hd : dead o0).
    { destruct (u32 c =? 0)%Z.
      - destruct (inp e (poss thn)) eqn:Et.
        + exfalso. exact (nodup_app_disj _ _ _ e Hnb (inp_in _ _ Et) Hp).
        + exact (Hl k els e H (NoDup_app_remove_l _ _ Hnb) _ _ _ _ E0 Hin).
      - rewrite (in_inp e (poss thn) Hp) in H.
        exact (Hl k thn e H (NoDup_app_remove_r _ _ Hnb) _ _ _ _ E0 Hin). }
    rewrite (leave_dead _ _ _ Hd). exact Hd.
Qed.

Lemma dies_run : forall f, Dl f.
Proof.
  induction f as [|f IH]; intros k ns e H Hnd s tr o x Hr Hin.
  { cbn [run] in Hr. injection Hr as <- <-. destruct Hin. }
  destruct k as [|k]; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  cbn [dies_l] in H. cbn [run] in Hr. rewrite poss_cons in Hnd.
  destruct (node_run uo bo Or (run uo bo Or f) n s) as [t1 o1] eqn:E1.
  pose proof (node_trace_poss uo bo Or f n s t1 o1 E1) as Hp1.
  destruct (inp e (poss1 n)) eqn:Ein.
  - pose proof (inp_in _ _ Ein) as Hen.
    destruct (Nat.eqb (npos n) e) eqn:Ee.
    + apply andb_prop in H. destruct H as [Hs Hw].
      destruct (simple_run _ n s t1 o1 Hs E1) as (-> & [-> | (s' & ->)]).
      * injection Hr as <- <-. exact I.
      * destruct (run uo bo Or f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
        exact (proj1 (way_out_run r e Hw f s' t2 o2 E2)).
    + assert (H1 : In (e, x) t1 -> dead o1).
      { intros Hi. exact (dies_node f IH k n e H (NoDup_app_remove_r _ _ Hnd) s t1 o1 x E1 Hi). }
      destruct o1 as [s' | l s' | s' | |];
        try (injection Hr as <- <-; exact (H1 Hin)).
      destruct (run uo bo Or f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
      apply in_app_or in Hin. destruct Hin as [Hin | Hin]; [destruct (H1 Hin) |].
      exfalso. exact (nodup_app_disj _ _ _ e Hnd Hen (trace_poss uo bo Or f r s' t2 o2 E2 e x Hin)).
  - pose proof (inp_false _ _ Ein) as Hen.
    assert (H1 : ~ In (e, x) t1) by (intros Hi; exact (Hen (Hp1 e x Hi))).
    destruct o1 as [s' | l s' | s' | |];
      try (injection Hr as <- <-; contradiction).
    destruct (run uo bo Or f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
    apply in_app_or in Hin. destruct Hin as [Hin | Hin]; [contradiction |].
    exact (IH k r e H (NoDup_app_remove_l _ _ Hnd) s' t2 o2 x E2 Hin).
Qed.

(* A run that comes to `e` in `n` does not come to `other` in the list after. *)
Lemma leaves_before_run : forall k n r e other f s tr o x y,
  leaves_before k n r e other = true ->
  ~ In other (poss1 n) ->
  NoDup (poss (n :: r)) ->
  run uo bo Or (S f) (n :: r) s = (tr, o) ->
  In (e, x) tr -> In (other, y) tr -> False.
Proof.
  intros k n r e other f s tr o x y H Hno Hnd Hr He Ho.
  cbn [run] in Hr. rewrite poss_cons in Hnd.
  destruct (node_run uo bo Or (run uo bo Or f) n s) as [t1 o1] eqn:E1.
  pose proof (node_trace_poss uo bo Or f n s t1 o1 E1) as Hp1.
  assert (Hno1 : ~ In (other, y) t1) by (intros Hi; exact (Hno (Hp1 other y Hi))).
  unfold leaves_before in H.
  destruct (Nat.eqb (npos n) e) eqn:Ee.
  - apply andb_prop in H. destruct H as [Hs Hw].
    destruct (simple_run _ n s t1 o1 Hs E1) as (-> & [-> | (s' & ->)]).
    + injection Hr as <- <-. contradiction.
    + destruct (run uo bo Or f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
      destruct Ho as [Ho | Ho]; [apply Hno1; left; exact Ho |].
      exact (proj2 (way_out_run r other Hw f s' t2 o2 E2) y Ho).
  - pose proof (dies_l_in (S k) [n] e) as Hin0.
    assert (Hen : In e (poss1 n)).
    { destruct k as [|k]; [discriminate H |].
      destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                    | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
        cbn [dies_n] in H; try discriminate H; cbn [poss1]; right.
      - exact (dies_l_in k body e H).
      - exact (dies_l_in k body e H).
      - apply in_or_app. destruct (inp e (poss thn)) eqn:Et;
          [left; exact (inp_in _ _ Et) | right; exact (dies_l_in k els e H)]. }
    assert (H1 : In (e, x) t1 -> dead o1).
    { intros Hi. exact (dies_node f (dies_run f) k n e H (NoDup_app_remove_r _ _ Hnd) s t1 o1 x E1 Hi). }
    destruct o1 as [s' | l s' | s' | |];
      try (injection Hr as <- <-; contradiction).
    destruct (run uo bo Or f r s') as [t2 o2] eqn:E2. injection Hr as <- <-.
    apply in_app_or in He. destruct He as [He | He]; [destruct (H1 He) |].
    exact (nodup_app_disj _ _ _ e Hnd Hen (trace_poss uo bo Or f r s' t2 o2 E2 e x He)).
Qed.

(* Apart by the two arms of an `if`: both stand in the list. *)
Lemma apart_arms_in : forall k,
  (forall ns p q L, apart_l k ns p q = Some (false, L) -> In p (poss ns) /\ In q (poss ns))
  /\ (forall n p q L, apart_n k n p q = Some (false, L) -> In p (poss1 n) /\ In q (poss1 n)).
Proof.
  induction k as [|k [IHl IHn]]; split.
  - intros ns p q L H. discriminate H.
  - intros n p q L H. discriminate H.
  - intros ns p q L H. destruct ns as [|n r]; [discriminate H |].
    cbn [apart_l] in H. rewrite poss_cons.
    destruct (inp p (poss1 n) && inp q (poss1 n)) eqn:Eb.
    + destruct (IHn n p q L H) as (Hp & Hq). split; apply in_or_app; left; assumption.
    + destruct (inp p (poss1 n)).
      * destruct (leaves_before k n r p q); discriminate H.
      * destruct (inp q (poss1 n)).
        -- destruct (leaves_before k n r q p); discriminate H.
        -- destruct (IHl r p q L H) as (Hp & Hq). split; apply in_or_app; right; assumption.
  - intros n p q L H. cbn [apart_n] in H.
    destruct (Nat.eqb (npos n) p || Nat.eqb (npos n) q); [discriminate H |].
    destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                  | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
      try discriminate H; cbn [poss1].
    + destruct (IHl body p q L H) as (Hp & Hq). split; right; assumption.
    + destruct (apart_l k body p q) as [[w L0]|] eqn:Ea; [| discriminate H].
      destruct w; [discriminate H |].
      destruct (IHl body p q L0 Ea) as (Hp & Hq). split; right; assumption.
    + destruct (inp p (poss thn) && inp q (poss thn)) eqn:E1.
      { destruct (IHl thn p q L H) as (Hp & Hq). split; right; apply in_or_app; left; assumption. }
      destruct (inp p (poss els) && inp q (poss els)) eqn:E2.
      { destruct (IHl els p q L H) as (Hp & Hq). split; right; apply in_or_app; right; assumption. }
      destruct ((inp p (poss thn) && inp q (poss els)) || (inp q (poss thn) && inp p (poss els))) eqn:E3;
        [| discriminate H].
      apply orb_prop in E3. destruct E3 as [E3 | E3]; apply andb_prop in E3; destruct E3 as [Ea Eb];
        split; right; apply in_or_app.
      * left. exact (inp_in _ _ Ea).
      * right. exact (inp_in _ _ Eb).
      * right. exact (inp_in _ _ Eb).
      * left. exact (inp_in _ _ Ea).
Qed.

Definition Al (f : nat) : Prop :=
  forall k ns p q w L, apart_l k ns p q = Some (w, L) -> NoDup (poss ns) -> p <> q ->
    forall s tr o, run uo bo Or f ns s = (tr, o) -> scan L p q None tr <> None.

Definition An (f : nat) : Prop :=
  forall k n p q w L, apart_n k n p q = Some (w, L) -> NoDup (poss1 n) -> p <> q ->
    forall s t o, node_run uo bo Or (run uo bo Or f) n s = (t, o) -> scan L p q None t <> None.

Lemma apart_node : forall f, Al f -> An f.
Proof.
  intros f Hl k n p q w L H Hnd Hpq s t o E.
  destruct k as [|k]; [discriminate H |]. cbn [apart_n] in H.
  destruct (Nat.eqb (npos n) p || Nat.eqb (npos n) q) eqn:Eh; [discriminate H |].
  apply orb_false_iff in Eh. destruct Eh as [Ep Eq].
  apply Nat.eqb_neq in Ep. apply Nat.eqb_neq in Eq.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    try discriminate H; cbn [npos] in Ep, Eq; cbn [node_run] in E; cbn [poss1] in Hnd;
    inversion Hnd as [|a l0 Hni Hnb]; subst.
  - (* block *)
    destruct (run uo bo Or f body (with_stk s [])) as [t0 o0] eqn:E0. injection E as <- <-.
    rewrite (scan_skip L p q pos s t0 Ep Eq).
    exact (Hl k body p q w L H Hnb Hpq _ _ _ E0).
  - (* loop *)
    destruct (apart_l k body p q) as [[w0 L0]|] eqn:Ea; [| discriminate H].
    destruct w0; [discriminate H |]. injection H as <- <-.
    destruct (run uo bo Or f body (with_stk s [])) as [t0 o0] eqn:E0.
    assert (H0 : scan (pos :: L0) p q None t0 <> None).
    { apply (scan_mono L0 (pos :: L0) p q t0 None None);
        [intros h Hh; right; exact Hh | right; reflexivity |].
      exact (Hl k body p q false L0 Ea Hnb Hpq _ _ _ E0). }
    assert (Hplain : forall t', ((pos, s) :: t0, leave res (cstk s) o0) = (t', o) ->
                                scan (pos :: L0) p q None t' <> None).
    { intros t' Et. injection Et as <- _. rewrite (scan_skip (pos :: L0) p q pos s t0 Ep Eq). exact H0. }
    destruct o0 as [s' | l s' | s' | |]; try (exact (Hplain _ E)).
    destruct l as [|l]; [| exact (Hplain _ E)].
    destruct (run uo bo Or f [NLoop pos res body] (with_stk s' (cstk s))) as [t' o'] eqn:E'.
    injection E as <- <-.
    rewrite (scan_skip (pos :: L0) p q pos s (t0 ++ t') Ep Eq).
    rewrite scan_app.
    destruct (scan (pos :: L0) p q None t0) as [st1|] eqn:Es; [| exfalso; apply H0; reflexivity].
    destruct (proj1 (apart_arms_in k) body p q L0 Ea) as (Hpb & Hqb).
    assert (Hagain : scan (pos :: L0) p q None t' <> None).
    { apply (Hl (S (S k)) [NLoop pos res body] p q false (pos :: L0)) with (s := with_stk s' (cstk s)) (o := o');
        [| | exact Hpq | exact E'].
      - cbn [apart_l poss1].
        rewrite (in_inp p (pos :: flat_map poss1 body) (or_intror Hpb)).
        rewrite (in_inp q (pos :: flat_map poss1 body) (or_intror Hqb)).
        cbn [andb apart_n npos].
        destruct (Nat.eqb pos p) eqn:E1; [apply Nat.eqb_eq in E1; contradiction |].
        destruct (Nat.eqb pos q) eqn:E2; [apply Nat.eqb_eq in E2; contradiction |].
        cbn [orb]. rewrite Ea. reflexivity.
      - rewrite poss_cons. cbn [poss flat_map poss1]. rewrite app_nil_r. constructor; assumption. }
    destruct f as [|f].
    + cbn [run] in E'. injection E' as <- _. cbn [scan]. discriminate.
    + destruct (run_trace_head uo bo Or f _ _ _ _ _ E') as (t'' & ->). cbn [npos] in *.
      rewrite (scan_head (pos :: L0) p q pos _ t'' st1 (or_introl eq_refl) Ep Eq).
      rewrite (scan_head (pos :: L0) p q pos _ t'' None (or_introl eq_refl) Ep Eq) in Hagain.
      exact Hagain.
  - (* if *)
    destruct (cstk s) as [|c st].
    { injection E as <- _. rewrite (scan_skip L p q pos s [] Ep Eq). cbn [scan]. discriminate. }
    destruct (run uo bo Or f (if u32 c =? 0 then els else thn) (with_stk s [])) as [t0 o0] eqn:E0.
    injection E as <- _.
    rewrite (scan_skip L p q pos s t0 Ep Eq).
    pose proof (trace_poss uo bo Or f _ _ _ _ E0) as Hp0.
    pose proof (NoDup_app_remove_r _ _ Hnb) as Hnt.
    pose proof (NoDup_app_remove_l _ _ Hnb) as Hne.
    destruct (inp p (poss thn) && inp q (poss thn)) eqn:E1.
    { apply andb_prop in E1. destruct E1 as [Ept Eqt].
      destruct (u32 c =? 0)%Z.
      - destruct (scan_free L p q t0 None) as (st' & Hs & _); [| | rewrite Hs; discriminate].
        + intros x Hx. exact (nodup_app_disj _ _ _ p Hnb (inp_in _ _ Ept) (Hp0 p x Hx)).
        + intros x Hx. exact (nodup_app_disj _ _ _ q Hnb (inp_in _ _ Eqt) (Hp0 q x Hx)).
      - exact (Hl k thn p q w L H Hnt Hpq _ _ _ E0). }
    destruct (inp p (poss els) && inp q (poss els)) eqn:E2.
    { apply andb_prop in E2. destruct E2 as [Epe Eqe].
      destruct (u32 c =? 0)%Z.
      - exact (Hl k els p q w L H Hne Hpq _ _ _ E0).
      - destruct (scan_free L p q t0 None) as (st' & Hs & _); [| | rewrite Hs; discriminate].
        + intros x Hx. exact (nodup_app_disj _ _ _ p Hnb (Hp0 p x Hx) (inp_in _ _ Epe)).
        + intros x Hx. exact (nodup_app_disj _ _ _ q Hnb (Hp0 q x Hx) (inp_in _ _ Eqe)). }
    destruct ((inp p (poss thn) && inp q (poss els)) || (inp q (poss thn) && inp p (poss els))) eqn:E3;
      [| discriminate H].
    injection H as <- <-.
    apply scan_not_both. intros [[x Hx] [y Hy]].
    pose proof (Hp0 p x Hx) as Hpa. pose proof (Hp0 q y Hy) as Hqa.
    apply orb_prop in E3. destruct E3 as [E3 | E3]; apply andb_prop in E3; destruct E3 as [Ea Eb];
      apply inp_in in Ea; apply inp_in in Eb; destruct (u32 c =? 0)%Z.
    + exact (nodup_app_disj _ _ _ p Hnb Ea Hpa).
    + exact (nodup_app_disj _ _ _ q Hnb Hqa Eb).
    + exact (nodup_app_disj _ _ _ q Hnb Ea Hqa).
    + exact (nodup_app_disj _ _ _ p Hnb Hpa Eb).
Qed.

Lemma apart_list : forall f, Al f.
Proof.
  induction f as [|f IH]; intros k ns p q w L H Hnd Hpq s tr o Hr.
  { cbn [run] in Hr. injection Hr as <- _. cbn [scan]. discriminate. }
  destruct k as [|k]; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  cbn [apart_l] in H. pose proof Hr as Hr0. cbn [run] in Hr. pose proof Hnd as Hnd0. rewrite poss_cons in Hnd.
  destruct (node_run uo bo Or (run uo bo Or f) n s) as [t1 o1] eqn:E1.
  pose proof (node_trace_poss uo bo Or f n s t1 o1 E1) as Hp1.
  destruct (inp p (poss1 n) && inp q (poss1 n)) eqn:Eb.
  - apply andb_prop in Eb. destruct Eb as [Epn Eqn].
    pose proof (apart_node f IH k n p q w L H (NoDup_app_remove_r _ _ Hnd) Hpq s t1 o1 E1) as H1.
    destruct o1 as [s' | l s' | s' | |]; try (injection Hr as <- _; exact H1).
    destruct (run uo bo Or f r s') as [t2 o2] eqn:E2. injection Hr as <- _.
    rewrite scan_app.
    destruct (scan L p q None t1) as [st1|]; [| exfalso; apply H1; reflexivity].
    pose proof (trace_poss uo bo Or f r s' t2 o2 E2) as Hp2.
    destruct (scan_free L p q t2 st1) as (st' & Hs & _); [| | rewrite Hs; discriminate].
    + intros x Hx. exact (nodup_app_disj _ _ _ p Hnd (inp_in _ _ Epn) (Hp2 p x Hx)).
    + intros x Hx. exact (nodup_app_disj _ _ _ q Hnd (inp_in _ _ Eqn) (Hp2 q x Hx)).
  - destruct (inp p (poss1 n)) eqn:Epn.
    + cbn [andb] in Eb.
      destruct (leaves_before k n r p q) eqn:El; [| discriminate H]. injection H as <- <-.
      apply scan_not_both. intros [[x Hx] [y Hy]].
      exact (leaves_before_run k n r p q f s tr o x y El (inp_false _ _ Eb) Hnd0 Hr0 Hx Hy).
    + destruct (inp q (poss1 n)) eqn:Eqn.
      * destruct (leaves_before k n r q p) eqn:El; [| discriminate H]. injection H as <- <-.
        apply scan_not_both. intros [[x Hx] [y Hy]].
        exact (leaves_before_run k n r q p f s tr o y x El (inp_false _ _ Epn) Hnd0 Hr0 Hy Hx).
      * destruct (scan_free L p q t1 None) as (st' & Hs & Hnone).
        { intros x Hx. exact (inp_false _ _ Epn (Hp1 p x Hx)). }
        { intros x Hx. exact (inp_false _ _ Eqn (Hp1 q x Hx)). }
        rewrite (Hnone eq_refl) in Hs.
        destruct o1 as [s' | l s' | s' | |]; try (injection Hr as <- _; rewrite Hs; discriminate).
        destruct (run uo bo Or f r s') as [t2 o2] eqn:E2. injection Hr as <- _.
        rewrite scan_app, Hs.
        exact (IH k r p q w L H (NoDup_app_remove_l _ _ Hnd) Hpq s' t2 o2 E2).
Qed.

(* ══ THE THEOREMS ══════════════════════════════════════════════════════ *)

(* The tree says `p` and `q` are apart: in every run, between a time the run
   is at one of them and a later time it is at the other, it is at the head
   of a loop of `L`. *)
Theorem apart_run : forall k tree p q w L,
  apart_l k tree p q = Some (w, L) ->
  NoDup (poss tree) ->
  p <> q ->
  forall fuel s tr o,
    run uo bo Or fuel tree s = (tr, o) ->
    forall t1 e1 x t2 e2 y t3,
      tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
      (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
      exists h z, In h L /\ In (h, z) t2.
Proof.
  intros k tree p q w L H Hnd Hpq fuel s tr o Hr.
  exact (scan_says L p q tr Hpq (apart_list fuel k tree p q w L H Hnd Hpq s tr o Hr)).
Qed.

(* With no loop that holds both: no run comes to both. *)
Theorem apart_never : forall k tree p q w,
  apart_l k tree p q = Some (w, []) ->
  NoDup (poss tree) ->
  p <> q ->
  forall fuel s tr o,
    run uo bo Or fuel tree s = (tr, o) ->
    forall x y, In (p, x) tr -> In (q, y) tr -> False.
Proof.
  intros k tree p q w H Hnd Hpq fuel s tr o Hr.
  exact (scan_nil_never p q tr Hpq (apart_list fuel k tree p q w [] H Hnd Hpq s tr o Hr)).
Qed.

End Apart.

(* Apart by a way out: under no loop. *)
Lemma apart_way_out_nil : forall k,
  (forall ns p q L, apart_l k ns p q = Some (true, L) -> L = [])
  /\ (forall n p q L, apart_n k n p q = Some (true, L) -> L = []).
Proof.
  induction k as [|k [IHl IHn]]; split.
  - intros ns p q L H. discriminate H.
  - intros n p q L H. discriminate H.
  - intros ns p q L H. destruct ns as [|n r]; [discriminate H |]. cbn [apart_l] in H.
    destruct (inp p (poss1 n) && inp q (poss1 n)); [exact (IHn n p q L H) |].
    destruct (inp p (poss1 n)).
    + destruct (leaves_before k n r p q); [injection H as <-; reflexivity | discriminate H].
    + destruct (inp q (poss1 n)).
      * destruct (leaves_before k n r q p); [injection H as <-; reflexivity | discriminate H].
      * exact (IHl r p q L H).
  - intros n p q L H. cbn [apart_n] in H.
    destruct (Nat.eqb (npos n) p || Nat.eqb (npos n) q); [discriminate H |].
    destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                  | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
      try discriminate H.
    + exact (IHl body p q L H).
    + destruct (apart_l k body p q) as [[[|] L0]|]; discriminate H.
    + destruct (inp p (poss thn) && inp q (poss thn)); [exact (IHl thn p q L H) |].
      destruct (inp p (poss els) && inp q (poss els)); [exact (IHl els p q L H) |].
      destruct ((inp p (poss thn) && inp q (poss els)) || (inp q (poss thn) && inp p (poss els)));
        discriminate H.
Qed.

Print Assumptions apart_run.
Print Assumptions apart_never.

(* ── what `L` is: loops of the tree that hold both ── *)

(* The tree has a loop at byte `h` with body `b`. *)
Inductive loop_in : list node -> nat -> list node -> Prop :=
  | LHere : forall pos res body r, loop_in (NLoop pos res body :: r) pos body
  | LNext : forall n r h b, loop_in r h b -> loop_in (n :: r) h b
  | LBlock : forall pos res body r h b, loop_in body h b -> loop_in (NBlock pos res body :: r) h b
  | LLoop : forall pos res body r h b, loop_in body h b -> loop_in (NLoop pos res body :: r) h b
  | LThen : forall pos res he thn els r h b, loop_in thn h b -> loop_in (NIf pos res he thn els :: r) h b
  | LElse : forall pos res he thn els r h b, loop_in els h b -> loop_in (NIf pos res he thn els :: r) h b.

Lemma loop_in_head : forall n r h b, loop_in [n] h b -> loop_in (n :: r) h b.
Proof.
  intros n r h b H. inversion H; subst.
  - apply LHere.
  - match goal with Hx : loop_in [] _ _ |- _ => inversion Hx end.
  - apply LBlock. assumption.
  - apply LLoop. assumption.
  - apply LThen. assumption.
  - apply LElse. assumption.
Qed.

Lemma apart_heads : forall k,
  (forall ns p q w L, apart_l k ns p q = Some (w, L) ->
     forall h, In h L -> exists b, loop_in ns h b /\ In p (poss b) /\ In q (poss b))
  /\ (forall n p q w L, apart_n k n p q = Some (w, L) ->
     forall h, In h L -> exists b, loop_in [n] h b /\ In p (poss b) /\ In q (poss b)).
Proof.
  induction k as [|k [IHl IHn]]; split.
  - intros ns p q w L H. discriminate H.
  - intros n p q w L H. discriminate H.
  - intros ns p q w L H h Hh. destruct ns as [|n r]; [discriminate H |]. cbn [apart_l] in H.
    destruct (inp p (poss1 n) && inp q (poss1 n)).
    { destruct (IHn n p q w L H h Hh) as (b & Hb & Hp & Hq).
      exists b. split; [exact (loop_in_head n r h b Hb) | split; assumption]. }
    destruct (inp p (poss1 n)).
    { destruct (leaves_before k n r p q); [injection H as <- <-; destruct Hh | discriminate H]. }
    destruct (inp q (poss1 n)).
    { destruct (leaves_before k n r q p); [injection H as <- <-; destruct Hh | discriminate H]. }
    destruct (IHl r p q w L H h Hh) as (b & Hb & Hp & Hq).
    exists b. split; [exact (LNext n r h b Hb) | split; assumption].
  - intros n p q w L H h Hh. cbn [apart_n] in H.
    destruct (Nat.eqb (npos n) p || Nat.eqb (npos n) q); [discriminate H |].
    destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                  | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
      try discriminate H.
    + destruct (IHl body p q w L H h Hh) as (b & Hb & Hp & Hq).
      exists b. split; [exact (LBlock pos res body [] h b Hb) | split; assumption].
    + destruct (apart_l k body p q) as [[w0 L0]|] eqn:Ea; [| discriminate H].
      destruct w0; [discriminate H |]. injection H as <- <-.
      destruct Hh as [<- | Hh].
      * destruct (proj1 (apart_arms_in k) body p q L0 Ea) as (Hp & Hq).
        exists body. split; [apply LHere | split; assumption].
      * destruct (IHl body p q false L0 Ea h Hh) as (b & Hb & Hp & Hq).
        exists b. split; [exact (LLoop pos res body [] h b Hb) | split; assumption].
    + destruct (inp p (poss thn) && inp q (poss thn)).
      { destruct (IHl thn p q w L H h Hh) as (b & Hb & Hp & Hq).
        exists b. split; [exact (LThen pos res he thn els [] h b Hb) | split; assumption]. }
      destruct (inp p (poss els) && inp q (poss els)).
      { destruct (IHl els p q w L H h Hh) as (b & Hb & Hp & Hq).
        exists b. split; [exact (LElse pos res he thn els [] h b Hb) | split; assumption]. }
      destruct ((inp p (poss thn) && inp q (poss els)) || (inp q (poss thn) && inp p (poss els)));
        [injection H as <- <-; destruct Hh | discriminate H].
Qed.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* `local.get 0 ; call 1 ; local.get 0 ; call 1 ; return`: two calls on ONE
   way out. The second stands before the `return`: not apart. *)
Example two_calls_on_one_way_out_are_not_apart :
  apart_l 20 [ NPlain 0 (QGet 0); NCall 2 1 1 0; NPlain 4 (QGet 0); NCall 6 1 1 0; NReturn 8 ] 2 6 = None.
Proof. vm_compute. reflexivity. Qed.

(* The same when the second is a tail call (read as the call, then a
   `return` one byte on). *)
Example nor_is_a_call_apart_from_the_tail_call_it_runs_into :
  apart_l 20 [ NPlain 0 (QGet 0); NCall 2 1 1 0; NPlain 4 (QGet 0); NCall 6 1 1 0; NReturn 7 ] 2 6 = None.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 1 ; if ; local.get 0 ; call 1 ; return ; end ; local.get 0 ;
   call 1`: the first is on a way out that is left before the second. *)
Example a_call_on_a_way_out_is_apart_from_one_after_it :
  apart_l 20 [ NPlain 0 (QGet 1);
               NIf 2 false false [ NPlain 4 (QGet 0); NCall 6 1 1 0; NReturn 8 ] [];
               NPlain 10 (QGet 0); NCall 12 1 1 0 ] 6 12 = Some (true, []).
Proof. vm_compute. reflexivity. Qed.

(* A branch out of a block is no way out of the function. *)
Example a_branch_out_of_a_block_is_no_way_out :
  apart_l 20 [ NBlock 0 false [ NPlain 2 (QGet 0); NCall 4 1 1 0; NBr 6 0 ];
               NPlain 9 (QGet 0); NCall 11 1 1 0 ] 4 11 = None.
Proof. vm_compute. reflexivity. Qed.

(* The two arms of an `if`. *)
Example the_two_arms_of_an_if_are_apart :
  apart_l 20 [ NPlain 0 (QGet 1);
               NIf 2 false true [ NPlain 4 (QGet 0); NCall 6 1 1 0 ] [ NPlain 9 (QGet 0); NCall 11 1 1 0 ] ]
          6 11 = Some (false, []).
Proof. vm_compute. reflexivity. Qed.

(* The same inside a loop: apart once a turn; the loop's head is named. *)
Example the_two_arms_inside_a_loop_name_its_head :
  apart_l 20 [ NLoop 0 false
                 [ NPlain 2 (QGet 1);
                   NIf 4 false true [ NPlain 6 (QGet 0); NCall 8 1 1 0 ] [ NPlain 11 (QGet 0); NCall 13 1 1 0 ];
                   NBr 16 0 ] ]
          8 13 = Some (false, [0%nat]).
Proof. vm_compute. reflexivity. Qed.

(* A way out inside a loop that holds both is not taken: the later call may
   run in an earlier turn. *)
Example a_way_out_inside_a_loop_is_not_taken :
  apart_l 20 [ NLoop 0 false
                 [ NPlain 2 (QGet 1);
                   NIf 4 false false [ NPlain 6 (QGet 0); NCall 8 1 1 0; NReturn 10 ] [];
                   NPlain 12 (QGet 0); NCall 14 1 1 0; NBr 16 0 ] ]
          8 14 = None.
Proof. vm_compute. reflexivity. Qed.

(* The head of a block is not apart from a call inside it. *)
Example a_block_is_not_apart_from_what_it_holds :
  apart_l 20 [ NBlock 0 false [ NPlain 2 (QGet 0); NCall 4 1 1 0; NReturn 6 ] ] 0 4 = None.
Proof. vm_compute. reflexivity. Qed.
