(* Almide trust spine — a frame NO certificate makes the release rule accept.

   GuardRelease.v's `release_ok` judges the certificates it is given. When
   the proposer gives none, that is the proposer's word: another proposer
   might have found some. This file has the kernel say it: whatever
   certificates are proposed, with windows of at most `W` bytes, the rule
   refuses the frame.

   How. For one call the kernel finds itself, it tries EVERY window of at
   most `W` bytes that ends in the call (`istarts` walks the body once and
   lists every byte an instruction starts at), runs each as `rnode_ok` does,
   and keeps what each shows the call is handed (`views`). An event the call
   may take is then one that names nothing, or one whose name stands for a
   holder some window shows (`allowed`; `rfits` tries the holders a name can
   stand for: the local, the word of its block the operand was read from,
   the cell's occupant, the global). `allowed_complete`: every certificate
   `rel_ok1` accepts for the call, with its window within `W`, gives the
   call one of these events.

   The refusal is a set of calls, checked: every two of them are NOT in the
   two arms of one `if` (`together`), so the rule gives them different
   events; and the events they may take, all together, are fewer than the
   calls. `release_none_sound`: then `release_ok` is false of every list of
   certificates whose windows are within `W` (`release_within`). One call
   that may take no event at all is the smallest such set.

   What this does NOT say: that no certificate with a longer window exists
   (the bound is part of the rule as it is frozen: `release_within`); that
   the frame is wrong (a healthy frame may be one the rule cannot place);
   nor that a frame with no such set has certificates (a frame may be left
   with neither).

   `release_frame` and `release_refused` are the two answers with the table
   of signatures the kernel makes itself from the module's sections
   (GuardSigs.v's `sigs_all`: every function that leaves at most one value),
   so that neither answer rests on a table somebody chose.
   `release_refused_sound`: a refused frame is one `release_frame` accepts
   with no certificates at all.

   Not here, and so trusted: what GuardRelease.v lists (the body, the
   release routines, the events), and that the three sections are the
   module's. *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardRelease GuardSigs.
Import ListNotations.
Open Scope Z_scope.

(* ── every byte an instruction starts at, in one walk ── *)

Fixpoint istarts (fuel : nat) (bs : list Z) (pos : nat) : list nat :=
  pos :: match fuel with
         | O => []
         | S f =>
             match step1x bs with
             | Some r =>
                 if (0 <? length bs - length r)%nat
                 then istarts f r (pos + (length bs - length r))
                 else []
             | None => []
             end
         end.

Lemma starts_in : forall fuel bs a pos,
  starts fuel bs a = true -> In (pos + a)%nat (istarts fuel bs pos).
Proof.
  induction fuel as [|f IH]; intros bs a pos H.
  - destruct a as [|a]; [| discriminate H].
    cbn [istarts]. left. lia.
  - destruct a as [|a].
    + cbn [istarts]. left. lia.
    + cbn [starts] in H. cbn [istarts].
      destruct (step1x bs) as [r|]; [| discriminate H].
      cbv zeta in H.
      destruct ((length bs - length r <=? S a)%nat && (0 <? length bs - length r)%nat) eqn:E;
        [| discriminate H].
      apply andb_prop in E. destruct E as [E1 E2].
      rewrite E2. right.
      apply Nat.leb_le in E1.
      replace (pos + S a)%nat
        with (pos + (length bs - length r) + (S a - (length bs - length r)))%nat by lia.
      exact (IH r (S a - (length bs - length r))%nat (pos + (length bs - length r))%nat H).
Qed.

(* ── what one window shows the call is handed ── *)

Definition view : Type := (list (Z * ptm) * nat * nat * ptm)%type.

Definition shown (sigs : list (Z * (nat * bool))) (alloc r : Z) (bs : list Z) : option view :=
  match pdecs sigs alloc (S (length bs + 0)) bs [] [] with
  | Some (ws, FCall f) =>
      if f =? r then
        match prun ws (mkP [] [] [] O O O []) with
        | Some s =>
            match pstk s with
            | t :: _ => Some (penv s, pmem s, pglo s, t)
            | [] => None
            end
        | None => None
        end
      else None
  | _ => None
  end.

Lemma rnode_shown : forall sigs alloc r bs h,
  rnode_ok sigs alloc r bs h = true ->
  exists e m g t, shown sigs alloc r bs = Some (e, m, g, t) /\ rheld h e m g t = true.
Proof.
  intros sigs alloc r bs h H. unfold rnode_ok in H. unfold shown.
  destruct (pdecs sigs alloc (S (length bs + 0)) bs [] []) as [[ws f]|]; [| discriminate H].
  destruct f as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [Hf H]. rewrite Hf.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|]; [| discriminate H].
  destruct (pstk s) as [|t rr]; [discriminate H |].
  exists (penv s), (pmem s), (pglo s), t. split; [reflexivity | exact H].
Qed.

(* The holders a recorded name can stand for, given the operand: its local,
   the cell's occupant, the global, and the word of the local's block at the
   very offset the operand was read from. *)
Definition hcands (n : Z) (t : ptm) : list rholder :=
  RLocal n :: RWord (n - 2684354560) 12 :: RGlobal (n - 3221225472)
  :: match t with
     | XM _ _ off _ => [RWord n off]
     | _ => []
     end.

Definition rfits (n : Z) (x : view) : bool :=
  let '(e, m, g, t) := x in
  existsb (fun h => names h n && rheld h e m g t) (hcands n t).

Lemma rfits_complete : forall h n e m g t,
  names h n = true -> rheld h e m g t = true -> rfits n (e, m, g, t) = true.
Proof.
  intros h n e m g t Hn Hh. unfold rfits. apply existsb_exists.
  assert (Hin : In h (hcands n t)).
  { destruct h as [l | l off | x]; cbn [names] in Hn.
    - apply andb_prop in Hn. destruct Hn as [Hl _]. apply Z.eqb_eq in Hl. subst l.
      cbn [hcands]. left. reflexivity.
    - apply orb_prop in Hn. destruct Hn as [Hn | Hn].
      + apply andb_prop in Hn. destruct Hn as [Hn _].
        apply andb_prop in Hn. destruct Hn as [Hl _]. apply Z.eqb_eq in Hl. subst l.
        cbn [rheld] in Hh.
        destruct t as [x | v1 g1 | z | v1 op1 off1 a1 | k | k x | k | o a1 | o a1 b1 | a1 b1 c1];
          try discriminate Hh.
        apply andb_prop in Hh. destruct Hh as [Hh _].
        apply andb_prop in Hh. destruct Hh as [Hh _].
        apply andb_prop in Hh. destruct Hh as [_ Hoff]. apply Z.eqb_eq in Hoff. subst off1.
        cbn [hcands]. right. right. right. left. reflexivity.
      + apply andb_prop in Hn. destruct Hn as [Hn Hoff].
        apply andb_prop in Hn. destruct Hn as [Hn _].
        apply andb_prop in Hn. destruct Hn as [Hl _].
        apply Z.eqb_eq in Hl. apply Z.eqb_eq in Hoff. subst n off.
        cbn [hcands]. right. left. f_equal. lia.
    - apply andb_prop in Hn. destruct Hn as [Hn _].
      apply andb_prop in Hn. destruct Hn as [Hl _]. apply Z.eqb_eq in Hl. subst n.
      cbn [hcands]. right. right. left. f_equal. lia. }
  exists h. split; [exact Hin |]. rewrite Hn, Hh. reflexivity.
Qed.

(* Every window of at most `W` bytes that ends in the call, and what each
   shows. `sts`: the bytes instructions start at. *)
Definition views (W : nat) (sigs : list (Z * (nat * bool))) (alloc : Z) (body : list Z)
                 (sts : list nat) (call : nat * nat * Z) : list view :=
  let '(p, used, r) := call in
  flat_map (fun a =>
              if (a <=? p)%nat && (p + used - a <=? W)%nat then
                match shown sigs alloc r (sub body a (p + used - a)) with
                | Some x => [x]
                | None => []
                end
              else []) sts.

(* The events the call may take: one that names nothing; one whose name
   stands for a holder some window shows; one that is a move of a local over
   a stretch the call stands in, whose window (from the stretch's first
   byte: the one window there is) hands the call what the local held there
   (`moved_ok1`, the very check `rel_ok1` makes). The walk for a move is made
   only when no window showed a holder. *)
Definition allowed (mvs : list (option (nat * nat))) (W : nat) (sigs : list (Z * (nat * bool))) (alloc : Z)
                   (body : list Z)
                   (sts : list nat) (evs : list (option Z)) (call : nat * nat * Z) : list nat :=
  let vs := views W sigs alloc body sts call in
  filter (fun e =>
            match nth_error evs e with
            | Some None => true
            | Some (Some n) =>
                if existsb (rfits n) vs then true else moved_ok1 mvs sigs alloc body evs call e
            | None => false
            end) (seq 0 (length evs)).

(* A certificate's window is within `W` bytes. A moved credit's window is
   the record's stretch up to the call, whatever its length. *)
Definition cshort (W : nat) (call : nat * nat * Z) (c : rcert) : bool :=
  match c with
  | RNamed _ _ a => (fst (fst call) + snd (fst call) - a <=? W)%nat
  | RFree _ => true
  | RMoved _ => true
  end.

Lemma allowed_complete : forall mvs W sigs alloc body evs call c,
  rel_ok1 mvs sigs alloc body evs call c = true ->
  cshort W call c = true ->
  In (ev_of c) (allowed mvs W sigs alloc body (istarts (S (length body)) body O) evs call).
Proof.
  intros mvs W sigs alloc body evs [[p used] r] c H Hs. unfold allowed.
  apply filter_In. unfold rel_ok1 in H.
  destruct c as [e h a | e | e]; cbn [ev_of].
  3: { pose proof H as Hm. unfold moved_ok1 in H.
       destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
       split.
       - apply in_seq. split; [lia |]. cbn [Nat.add].
         apply nth_error_Some. rewrite En. discriminate.
       - cbv beta. try rewrite En. cbv iota.
         destruct (existsb (rfits n) (views W sigs alloc body (istarts (S (length body)) body O) (p, used, r)));
           [reflexivity | exact Hm]. }
  - destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
    split.
    + apply in_seq. split; [lia |]. cbn [Nat.add].
      apply nth_error_Some. rewrite En. discriminate.
    + cbv beta. try rewrite En. cbv iota.
      apply andb_prop in H. destruct H as [H Hn].
      apply andb_prop in H. destruct H as [H Hst].
      apply andb_prop in H. destruct H as [Hnm Hap].
      destruct (rnode_shown sigs alloc r (sub body a (p + used - a)) h Hn) as (e' & m & g & t & Hsh & Hh).
      assert (Hex : existsb (rfits n) (views W sigs alloc body (istarts (S (length body)) body O) (p, used, r)) = true).
      { apply existsb_exists. exists (e', m, g, t).
        split; [| exact (rfits_complete h n e' m g t Hnm Hh)].
        unfold views. apply in_flat_map. exists a. split.
        * exact (starts_in (S (length body)) body a O Hst).
        * cbn [cshort fst snd] in Hs. rewrite Hap, Hs. cbn [andb].
          rewrite Hsh. left. reflexivity. }
      rewrite Hex. reflexivity.
  - destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
    split.
    + apply in_seq. split; [lia |]. cbn [Nat.add].
      apply nth_error_Some. rewrite En. discriminate.
    + cbv beta. try rewrite En. reflexivity.
Qed.

(* ── calls the rule gives different events ── *)

(* `xs` number calls (their places in the kernel's own list), each before
   the next ones, and every two of them are NOT apart. *)
Fixpoint together (body : list Z) (calls : list (nat * nat * Z)) (xs : list nat) : bool :=
  match xs with
  | [] => true
  | i :: r =>
      match nth_error calls i with
      | Some (p, _, _) =>
          forallb (fun j =>
                     (i <? j)%nat
                     && match nth_error calls j with
                        | Some (q, _, _) => negb (apart (S (length body)) body p q)
                        | None => false
                        end) r
          && together body calls r
      | None => false
      end
  end.

Definition allowed_all (mvs : list (option (nat * nat))) (W : nat) (sigs : list (Z * (nat * bool))) (alloc : Z)
                       (body : list Z)
                       (evs : list (option Z)) (calls : list (nat * nat * Z)) (xs : list nat)
  : list nat :=
  let sts := istarts (S (length body)) body O in
  nodup Nat.eq_dec
    (flat_map (fun i =>
                 match nth_error calls i with
                 | Some call => allowed mvs W sigs alloc body sts evs call
                 | None => []
                 end) xs).

(* The refusal: the calls `xs` need different events, and may take fewer
   events than they are. *)
Definition release_none (mvs : list (option (nat * nat))) (W : nat) (sigs : list (Z * (nat * bool))) (alloc : Z)
                        (rels : list Z)
                        (body : list Z) (evs : list (option Z)) (xs : list nat) : bool :=
  match rel_calls (S (length body)) rels body O false [] with
  | Some calls =>
      together body calls xs
      && (length (allowed_all mvs W sigs alloc body evs calls xs) <? length xs)%nat
  | None => false
  end.

(* The rule as it is frozen: `release_ok`, every window within `W` bytes (a
   moved credit's window is the record's stretch). *)
Definition release_within (mvs : list (option (nat * nat))) (W : nat) (sigs : list (Z * (nat * bool))) (alloc : Z)
                          (rels : list Z)
                          (body : list Z) (evs : list (option Z)) (cs : list rcert) : bool :=
  release_ok mvs sigs alloc rels body evs cs
  && match rel_calls (S (length body)) rels body O false [] with
     | Some calls => forallb (fun x => cshort W (fst x) (snd x)) (combine calls cs)
     | None => false
     end.

Lemma distinct_from_nth : forall body p e rest k q u r d,
  distinct_from body p e rest = true ->
  nth_error rest k = Some ((q, u, r), d) ->
  ev_of d = e ->
  apart (S (length body)) body p q = true.
Proof.
  intros body p e rest.
  induction rest as [|[[[q0 u0] r0] c0] rest IH]; intros k q u r d H Hn He.
  - destruct k; discriminate Hn.
  - cbn [distinct_from] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct k as [|k]; cbn [nth_error] in Hn.
    + injection Hn as Eq Eu Er Ec. subst q0 u0 r0 c0.
      rewrite He, Nat.eqb_refl in H1. exact H1.
    + exact (IH k q u r d H2 Hn He).
Qed.

Lemma distinct_nth : forall body xs i j p u r c q u' r' d,
  distinct body xs = true ->
  (i < j)%nat ->
  nth_error xs i = Some ((p, u, r), c) ->
  nth_error xs j = Some ((q, u', r'), d) ->
  ev_of d = ev_of c ->
  apart (S (length body)) body p q = true.
Proof.
  intros body xs.
  induction xs as [|[[[p0 u0] r0] c0] xs IH]; intros i j p u r c q u' r' d H Hij Hi Hj He.
  - destruct i; discriminate Hi.
  - cbn [distinct] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct i as [|i]; cbn [nth_error] in Hi.
    + injection Hi as Eq Eu Er Ec. subst p0 u0 r0 c0.
      destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      exact (distinct_from_nth body p (ev_of c) xs j q u' r' d H1 Hj He).
    + destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      apply (IH i j p u r c q u' r' d H2); [lia | exact Hi | exact Hj | exact He].
Qed.

Lemma nth_error_combine : forall (A B : Type) (l : list A) (l' : list B) i a b,
  nth_error l i = Some a -> nth_error l' i = Some b ->
  nth_error (combine l l') i = Some (a, b).
Proof.
  intros A B l. induction l as [|x l IH]; intros l' i a b Ha Hb.
  - destruct i; discriminate Ha.
  - destruct l' as [|y l']; [destruct i; discriminate Hb |].
    destruct i as [|i]; cbn [nth_error combine] in *.
    + injection Ha as ->. injection Hb as ->. reflexivity.
    + exact (IH l' i a b Ha Hb).
Qed.

Theorem release_none_sound : forall mvs W sigs alloc rels body evs xs,
  release_none mvs W sigs alloc rels body evs xs = true ->
  forall cs, release_within mvs W sigs alloc rels body evs cs = false.
Proof.
  intros mvs W sigs alloc rels body evs xs Hnone cs.
  destruct (release_within mvs W sigs alloc rels body evs cs) eqn:Hw; [exfalso | reflexivity].
  unfold release_within, release_ok in Hw. unfold release_none in Hnone.
  destruct (rel_calls (S (length body)) rels body O false []) as [calls|]; [| discriminate Hnone].
  apply andb_prop in Hw. destruct Hw as [Hok Hsh].
  apply andb_prop in Hok. destruct Hok as [Hok Hd].
  apply andb_prop in Hok. destruct Hok as [Hl Hf].
  apply Nat.eqb_eq in Hl.
  apply andb_prop in Hnone. destruct Hnone as [Ht Hn].
  apply Nat.ltb_lt in Hn.
  rewrite forallb_forall in Hf. rewrite forallb_forall in Hsh.
  set (evf := fun i => match nth_error cs i with Some c => ev_of c | None => O end).
  (* every call of `xs` has its certificate, and that takes an event the call may take *)
  assert (HA : forall ys, together body calls ys = true ->
               forall i, In i ys ->
                 exists p u r c, nth_error calls i = Some (p, u, r) /\ nth_error cs i = Some c
                   /\ In (ev_of c)
                         (allowed mvs W sigs alloc body (istarts (S (length body)) body O) evs (p, u, r))).
  { induction ys as [|i0 ys IH]; intros Hy i Hi; [destruct Hi |].
    cbn [together] in Hy.
    destruct (nth_error calls i0) as [[[p u] r]|] eqn:Ei0; [| discriminate Hy].
    apply andb_prop in Hy. destruct Hy as [_ Hy].
    destruct Hi as [Hi | Hi]; [subst i0 | exact (IH Hy i Hi)].
    assert (Hlt : (i < length cs)%nat).
    { rewrite <- Hl. apply nth_error_Some. rewrite Ei0. discriminate. }
    destruct (nth_error cs i) as [c|] eqn:Ec; [| apply nth_error_None in Ec; lia].
    exists p, u, r, c. split; [exact Ei0 |]. split; [reflexivity |].
    pose proof (nth_error_combine _ _ calls cs i (p, u, r) c Ei0 Ec) as Hc.
    apply nth_error_In in Hc.
    apply allowed_complete.
    - exact (Hf _ Hc).
    - exact (Hsh _ Hc). }
  (* no two calls of `xs` take one event *)
  assert (HB : forall ys, together body calls ys = true -> NoDup (map evf ys)).
  { induction ys as [|i ys IH]; intros Hy; [constructor |].
    pose proof (HA (i :: ys) Hy i (or_introl eq_refl)) as (p & u & r & c & Ei & Ec & _).
    cbn [together] in Hy. rewrite Ei in Hy.
    apply andb_prop in Hy. destruct Hy as [Hfar Hy].
    cbn [map]. constructor; [| exact (IH Hy)].
    intro Hin. apply in_map_iff in Hin. destruct Hin as (j & Hej & Hj).
    rewrite forallb_forall in Hfar. specialize (Hfar j Hj).
    apply andb_prop in Hfar. destruct Hfar as [Hij Hfar]. apply Nat.ltb_lt in Hij.
    pose proof (HA ys Hy j Hj) as (q & u' & r' & d & Ej & Ed & _).
    rewrite Ej in Hfar.
    unfold evf in Hej. rewrite Ec, Ed in Hej.
    pose proof (distinct_nth body (combine calls cs) i j p u r c q u' r' d Hd Hij
                  (nth_error_combine _ _ calls cs i (p, u, r) c Ei Ec)
                  (nth_error_combine _ _ calls cs j (q, u', r') d Ej Ed) Hej) as Hap.
    rewrite Hap in Hfar. discriminate Hfar. }
  assert (Hincl : incl (map evf xs) (allowed_all mvs W sigs alloc body evs calls xs)).
  { intros e He. apply in_map_iff in He. destruct He as (i & Hei & Hi).
    pose proof (HA xs Ht i Hi) as (p & u & r & c & Ei & Ec & Hal).
    unfold allowed_all. apply nodup_In. apply in_flat_map. exists i.
    split; [exact Hi |]. rewrite Ei. unfold evf in Hei. rewrite Ec in Hei. subst e. exact Hal. }
  pose proof (NoDup_incl_length (HB xs Ht) Hincl) as Hlen.
  rewrite length_map in Hlen. lia.
Qed.

Print Assumptions release_none_sound.

(* ── the frame, with the module's own table ──

   Both answers are about ONE rule: the table of signatures is the one the
   kernel makes from the module's sections (GuardSigs.v's `sigs_all`), not a
   proposer's choice; every window is within `W` bytes. *)
Definition release_frame (mvs : list (option (nat * nat))) (W : nat) (types imps funcs : list Z) (alloc : Z)
                         (rels : list Z)
                         (body : list Z) (evs : list (option Z)) (cs : list rcert) : bool :=
  match sigs_all types imps funcs with
  | Some sg => release_within mvs W sg alloc rels body evs cs
  | None => false
  end.

Definition release_refused (mvs : list (option (nat * nat))) (W : nat) (types imps funcs : list Z) (alloc : Z)
                           (rels : list Z)
                           (body : list Z) (evs : list (option Z)) (xs : list nat) : bool :=
  match sigs_all types imps funcs with
  | Some sg => release_none mvs W sg alloc rels body evs xs
  | None => false
  end.

(* An accepted frame is one `release_ok` accepts, with a table every entry
   of which is the sections' (`sigs_ok_sound`); `release_sound` says the
   rest. *)
Theorem release_frame_sound : forall mvs W types imps funcs alloc rels body evs cs,
  release_frame mvs W types imps funcs alloc rels body evs cs = true ->
  exists sg,
    sigs_ok types imps funcs sg = true
    /\ release_ok mvs sg alloc rels body evs cs = true.
Proof.
  intros mvs W types imps funcs alloc rels body evs cs H. unfold release_frame in H.
  destruct (sigs_all types imps funcs) as [sg|] eqn:Es; [| discriminate H].
  exists sg. split; [exact (sigs_all_ok types imps funcs sg Es) |].
  unfold release_within in H. apply andb_prop in H. destruct H as [H _]. exact H.
Qed.

(* A refused frame is one no certificates make the rule accept. *)
Theorem release_refused_sound : forall mvs W types imps funcs alloc rels body evs xs,
  release_refused mvs W types imps funcs alloc rels body evs xs = true ->
  forall cs, release_frame mvs W types imps funcs alloc rels body evs cs = false.
Proof.
  intros mvs W types imps funcs alloc rels body evs xs H cs.
  unfold release_refused in H. unfold release_frame.
  destruct (sigs_all types imps funcs) as [sg|]; [| reflexivity].
  exact (release_none_sound mvs W sg alloc rels body evs xs H cs).
Qed.

Print Assumptions release_frame_sound.
Print Assumptions release_refused_sound.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* `local.get 1 ; call 7 ; end`, the record holding one release of local 0:
   the one call may take no event, whatever the window. *)
Example a_release_of_another_local_has_no_certificate :
  release_none [] 64 [] 99 [7] [ 32; 1; 16; 7; 11 ] [ Some 0 ] [ 0%nat ] = true.
Proof. vm_compute. reflexivity. Qed.

(* The healthy one has no such refusal: its call may take the event. *)
Example a_recorded_release_is_not_refused :
  release_none [] 64 [] 99 [7] [ 32; 0; 16; 7; 11 ] [ Some 0 ] [ 0%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; call 7 ; local.get 0 ; call 7 ; end`, one recorded release:
   two calls on one way, one event between them. *)
Example a_doubled_release_has_no_certificate :
  release_none [] 64 [] 99 [7] [ 32; 0; 16; 7; 32; 0; 16; 7; 11 ] [ Some 0 ] [ 0%nat; 1%nat ] = true.
Proof. vm_compute. reflexivity. Qed.

(* The two arms of an `if` share one event: the two calls are apart, so they
   are no such set. *)
Example the_two_arms_of_an_if_are_not_refused :
  release_none [] 64 [] 99 [7]
    [ 32; 1; 4; 64; 32; 0; 16; 7; 5; 32; 0; 16; 7; 11; 11 ] [ Some 0 ] [ 0%nat; 1%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A copy made in the window is the holder's value: `local.get 0 ;
   local.set 1 ; local.get 1 ; call 7 ; end` is a release of local 0, found
   by the longer window; within 4 bytes the copy is not seen. *)
Example a_longer_window_shows_the_copy :
  release_none [] 64 [] 99 [7] [ 32; 0; 33; 1; 32; 1; 16; 7; 11 ] [ Some 0 ] [ 0%nat ] = false
  /\ release_none [] 4 [] 99 [7] [ 32; 0; 33; 1; 32; 1; 16; 7; 11 ] [ Some 0 ] [ 0%nat ] = true.
Proof. split; vm_compute; reflexivity. Qed.

(* An event that names nothing takes any call. *)
Example an_unnamed_event_refuses_nothing :
  release_none [] 64 [] 99 [7] [ 32; 1; 16; 7; 11 ] [ None ] [ 0%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* The same with the module's sections: types () -> () and (i32) -> (), no
   import, the frame's function of type 0 and the release routine (function
   1) of type 1. `local.get 0 ; call 1 ; end`, and the same handing local 1. *)
Example the_frame_with_the_modules_own_table :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 0; 16; 1; 11 ] [ Some 0 ] [ RNamed 0%nat (RLocal 0) 0%nat ] = true
  /\ release_refused [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 1; 16; 1; 11 ] [ Some 0 ] [ 0%nat ] = true.
Proof. split; vm_compute; reflexivity. Qed.

(* A release on a way out and the same release after the arms meet share one
   event: `local.get 1 ; if ; local.get 0 ; call 1 ; return ; end ;
   local.get 0 ; call 1 ; end` (calls at bytes 6 and 12). No run goes
   through both, and the two are no set the refusal counts. *)
Example a_release_on_a_way_out_shares_its_event :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 1; 4; 64; 32; 0; 16; 1; 15; 11; 32; 0; 16; 1; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 4%nat; RNamed 0%nat (RLocal 0) 10%nat ] = true
  /\ release_refused [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 1; 4; 64; 32; 0; 16; 1; 15; 11; 32; 0; 16; 1; 11 ] [ Some 0 ] [ 0%nat; 1%nat ] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* A branch out of a block is no way out of the function: after `block ;
   local.get 0 ; call 1 ; br 0 ; end` the run goes on to the second call. Two
   releases on one way, one event: no certificate. *)
Example a_branch_out_of_a_block_is_no_way_out :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 2; 64; 32; 0; 16; 1; 12; 0; 11; 32; 0; 16; 1; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 2%nat; RNamed 0%nat (RLocal 0) 9%nat ] = false
  /\ release_refused [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 2; 64; 32; 0; 16; 1; 12; 0; 11; 32; 0; 16; 1; 11 ] [ Some 0 ] [ 0%nat; 1%nat ] = true.
Proof. split; vm_compute; reflexivity. Qed.

(* Inside a loop the later call may run first and the run come round to the
   way out: `loop ; local.get 1 ; if ; local.get 0 ; call 1 ; return ; end ;
   local.get 0 ; call 1 ; br 0 ; end ; end`. The two do not share. *)
Example a_way_out_inside_a_loop_does_not_share :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 3; 64; 32; 1; 4; 64; 32; 0; 16; 1; 15; 11; 32; 0; 16; 1; 12; 0; 11; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 6%nat; RNamed 0%nat (RLocal 0) 12%nat ] = false
  /\ release_refused [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 3; 64; 32; 1; 4; 64; 32; 0; 16; 1; 15; 11; 32; 0; 16; 1; 12; 0; 11; 11 ] [ Some 0 ] [ 0%nat; 1%nat ] = true.
Proof. split; vm_compute; reflexivity. Qed.

(* Two releases on ONE way out are two releases of one run: `local.get 0 ;
   call 1 ; local.get 0 ; call 1 ; return ; end` (calls at bytes 2 and 6, the
   `return` at byte 8). The second call stands before the instruction that
   leaves, so the two do not share the one event: a doubled release, refused. *)
Example two_releases_on_one_way_out_do_not_share :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 0; 16; 1; 32; 0; 16; 1; 15; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 0%nat; RNamed 0%nat (RLocal 0) 4%nat ] = false
  /\ release_refused [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 0; 16; 1; 32; 0; 16; 1; 15; 11 ] [ Some 0 ] [ 0%nat; 1%nat ] = true.
Proof. split; vm_compute; reflexivity. Qed.

(* The same when the way out is the second release itself, as a tail call:
   `local.get 0 ; call 1 ; local.get 0 ; return_call 1 ; end`. *)
Example nor_does_a_release_share_with_the_tail_call_it_runs_into :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 0; 16; 1; 32; 0; 18; 1; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 0%nat; RNamed 0%nat (RLocal 0) 4%nat ] = false
  /\ release_refused [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 0; 16; 1; 32; 0; 18; 1; 11 ] [ Some 0 ] [ 0%nat; 1%nat ] = true.
Proof. split; vm_compute; reflexivity. Qed.

(* A window longer than the bound is not the frozen rule's. *)
Example a_window_beyond_the_bound_is_not_accepted :
  release_frame [] 3 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 0; 16; 1; 11 ] [ Some 0 ] [ RNamed 0%nat (RLocal 0) 0%nat ] = false.
Proof. vm_compute. reflexivity. Qed.

(* A moved credit, with the module's own table: `local.get 0 ; local.set 1 ;
   i32.const 0 ; local.set 0 ; local.get 1 ; call 1 ; end`. With the record
   giving the event the stretch (bytes 0 to 10) the frame is accepted and not
   refused; with no stretch (the event is no move) the kernel says no
   certificate exists. *)
Example a_moved_credit_with_the_modules_own_table :
  release_frame [ Some (0%nat, 10%nat) ] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 1; 11 ] [ Some 0 ] [ RMoved 0%nat ] = true
  /\ release_refused [ Some (0%nat, 10%nat) ] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 1; 11 ] [ Some 0 ] [ 0%nat ] = false
  /\ release_refused [ None ] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 0; 33; 1; 65; 0; 33; 0; 32; 1; 16; 1; 11 ] [ Some 0 ] [ 0%nat ] = true.
Proof. repeat split; vm_compute; reflexivity. Qed.
