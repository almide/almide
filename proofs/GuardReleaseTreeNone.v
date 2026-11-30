(* Almide trust spine — the release rule asked of the function's TREE alone:
   what it accepts, and what it refuses.

   GuardRelease.v's rule reads windows of the body's BYTES; GuardReleaseNone.v
   says when no certificates at all make it accept a frame (`release_refused`).
   GuardOwnAdequate.v made one call's check on the path the function's tree
   gives (`rtree_ok`, `mtree_ok`), and GuardReleaseTree.v made the sharing of
   one event a question to the tree (`shares`). The refusal stayed a statement
   about the bytes' windows: "no window of the bytes shows the call a holder".
   It did not say the TREE gives no such path, and the theorems about runs
   (`release_adequate`, `moved_adequate`, `apart_run`) are about the tree.

   Here both answers are about one rule, and that rule reads nothing but the
   tree:

     `release_on_tree`       every release call has a certificate the tree's
                             own path checks (`rtree_ok` within `W` bytes,
                             `mtree_ok` for a moved credit, an event that
                             names nothing), and every two calls given one
                             event are ones the tree says share it (`shares`);

     `release_on_tree_sound` then, in every run of the tree: each call is
                             handed what its certificate says, and between a
                             time the run is at one of two calls with one event
                             and a later time it is at the other, it is at the
                             head of a loop that holds both;

     `release_tree_none`     the kernel takes every path the tree gives to each
                             listed call within `W` bytes, collects the events
                             the call may take, and finds the listed calls --
                             no two of which the tree lets share an event,
                             whatever their certificates -- may take fewer
                             events than they are;

     `release_tree_none_sound`  then NO certificates make `release_on_tree`
                             accept.

   What it does NOT say. A refusal is about this rule's certificates: it is
   not a run in which a block is released twice. Which calls of the body need
   an event is still the reading of the bytes (`rel_calls`: the calls of the
   release routines that are not dead code), and the events are the record's,
   as a tool read them. A window's length is counted in bytes of the body
   (`W`), the starts are the bytes the tree's instructions stand at. Two calls
   that the tree says are apart by a way out, both handed a local that is
   assigned between them, are not counted as calls that must differ: the
   refusal is the weaker for it, never wrong. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardReleaseNone GuardThrough
  GuardApart GuardReleaseTree GuardOwnTree.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE RULE ON THE TREE ══════════════════════════════════════════════ *)

(* A moved credit: event `e` names a local and is a move over bytes `a` to
   `b`, the call stands there, and the tree's path from `a` hands the call
   what the local held at `a`. *)
Definition moved_tree1 (mvs : list (option (nat * nat))) (alloc : Z) (tree : list node)
                       (evs : list (option Z)) (call : nat * nat * Z) (e : nat) : bool :=
  let '(p, used, r) := call in
  match nth_error evs e, nth_error mvs e with
  | Some (Some n), Some (Some (a, b)) =>
      (0 <=? n) && (n <? 2684354560)
      && (a <=? p)%nat && (p <=? b)%nat
      && mtree_ok alloc r a p tree n
  | _, _ => false
  end.

(* One call's certificate. *)
Definition rel_tree1 (mvs : list (option (nat * nat))) (W : nat) (alloc : Z) (tree : list node)
                     (evs : list (option Z)) (call : nat * nat * Z) (c : rcert) : bool :=
  let '(p, used, r) := call in
  match c with
  | RFree e =>
      match nth_error evs e with
      | Some None => true
      | _ => false
      end
  | RNamed e h a =>
      match nth_error evs e with
      | Some (Some n) =>
          names h n
          && (a <=? p)%nat && (p + used - a <=? W)%nat
          && rtree_ok alloc r a p tree h
      | _ => false
      end
  | RMoved e => moved_tree1 mvs alloc tree evs (p, used, r) e
  end.

Definition release_on_tree (mvs : list (option (nat * nat))) (W : nat) (alloc : Z) (tree : list node)
                           (evs : list (option Z)) (calls : list (nat * nat * Z)) (cs : list rcert) : bool :=
  Nat.eqb (length calls) (length cs)
  && forallb (fun x => rel_tree1 mvs W alloc tree evs (fst x) (snd x)) (combine calls cs)
  && shares tree (combine calls cs).

(* What a certificate says of its call, in every run of the tree. *)
Definition says_tree (mvs : list (option (nat * nat))) (tree : list node) (evs : list (option Z))
                     (call : nat * nat * Z) (c : rcert) : Prop :=
  let '(p, used, r) := call in
  match c with
  | RFree e => nth_error evs e = Some None
  | RNamed e h a =>
      exists n,
        nth_error evs e = Some (Some n)
        /\ names h n = true
        /\ forall uo bo Or fuel s tr o,
             run uo bo Or fuel tree s = (tr, o) ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest, cstk x = v :: rest /\ handed_in h x v
  | RMoved e =>
      exists n a b,
        nth_error evs e = Some (Some n)
        /\ nth_error mvs e = Some (Some (a, b))
        /\ 0 <= n < 2684354560
        /\ (a <= p <= b)%nat
        /\ forall uo bo Or fuel s tr o,
             run uo bo Or fuel tree s = (tr, o) ->
             forall x, In (p, x) tr ->
             (1 <= length (cstk x))%nat ->
             exists v rest sa,
               cstk x = v :: rest /\ In (a, sa) tr /\ (cev sa <= cev x)%nat /\ v = cloc sa n
  end.

Lemma rel_tree1_sound : forall mvs W alloc tree evs call c,
  incb (poss tree) = true ->
  rel_tree1 mvs W alloc tree evs call c = true ->
  says_tree mvs tree evs call c.
Proof.
  intros mvs W alloc tree evs [[p used] r] c Hinc H.
  destruct c as [e h a | e | e]; cbn [rel_tree1 says_tree] in *.
  - destruct (nth_error evs e) as [[n|]|]; try discriminate H.
    apply andb_prop in H. destruct H as [H Hok].
    apply andb_prop in H. destruct H as [H _].
    apply andb_prop in H. destruct H as [Hn _].
    exists n. split; [reflexivity |]. split; [exact Hn |].
    exact (release_adequate alloc r a p tree h Hinc Hok).
  - destruct (nth_error evs e) as [[n|]|]; try discriminate H. reflexivity.
  - unfold moved_tree1 in H.
    destruct (nth_error evs e) as [[n|]|]; try discriminate H.
    destruct (nth_error mvs e) as [[[a b]|]|]; try discriminate H.
    apply andb_prop in H. destruct H as [H Hok].
    apply andb_prop in H. destruct H as [H Hb].
    apply andb_prop in H. destruct H as [H Ha].
    apply andb_prop in H. destruct H as [H0 H1].
    apply Z.leb_le in H0. apply Z.ltb_lt in H1. apply Nat.leb_le in Ha. apply Nat.leb_le in Hb.
    exists n, a, b. repeat (split; [first [reflexivity | lia] |]).
    exact (moved_adequate alloc r a p tree n Hinc Hok).
Qed.

Theorem release_on_tree_sound : forall mvs W alloc tree evs calls cs,
  incb (poss tree) = true ->
  release_on_tree mvs W alloc tree evs calls cs = true ->
  length calls = length cs
  /\ (forall i call c,
        nth_error calls i = Some call -> nth_error cs i = Some c -> says_tree mvs tree evs call c)
  /\ forall i j p u r c q u' r' d,
       (i < j)%nat ->
       nth_error (combine calls cs) i = Some ((p, u, r), c) ->
       nth_error (combine calls cs) j = Some ((q, u', r'), d) ->
       ev_of d = ev_of c ->
       exists w L,
         apart_l (tfuel tree) tree p q = Some (w, L)
         /\ forall uo bo Or fuel s tr o,
              run uo bo Or fuel tree s = (tr, o) ->
              forall t1 e1 x t2 e2 y t3,
                tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
                exists h z, In h L /\ In (h, z) t2.
Proof.
  intros mvs W alloc tree evs calls cs Hinc H. unfold release_on_tree in H.
  apply andb_prop in H. destruct H as [H Hsh].
  apply andb_prop in H. destruct H as [Hl Hf].
  apply Nat.eqb_eq in Hl. rewrite forallb_forall in Hf.
  split; [exact Hl |]. split.
  - intros i call c Hi Hc.
    pose proof (nth_error_combine _ _ calls cs i call c Hi Hc) as Hin.
    apply nth_error_In in Hin.
    exact (rel_tree1_sound mvs W alloc tree evs call c Hinc (Hf _ Hin)).
  - intros i j p u r c q u' r' d Hij Hi Hj He.
    pose proof (shares_nth _ _ i j p u r c q u' r' d Hsh Hij Hi Hj He) as Hs.
    destruct (share_ok_apart _ p q c d Hs) as (Hne & w & L & Ha).
    exists w, L. split; [exact Ha |].
    intros uo bo Or fuel s tr o Hr.
    exact (apart_run uo bo Or _ _ p q w L Ha (incb_nodup _ Hinc) Hne fuel s tr o Hr).
Qed.

Print Assumptions release_on_tree_sound.

(* ══ WHAT THE TREE SHOWS A CALL ════════════════════════════════════════ *)

(* The path the tree gives from byte `a` to the call at byte `p`, run by
   GuardPath.v's machine: the machine's state and the call's operand. *)
Definition shown_t (alloc r : Z) (a p : nat) (tree : list node) : option view :=
  match tree_reading_c alloc a p tree with
  | WFound ws (FCall f) =>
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

Lemma rtree_shown : forall alloc r a p tree h,
  rtree_ok alloc r a p tree h = true ->
  exists e m g t, shown_t alloc r a p tree = Some (e, m, g, t) /\ rheld h e m g t = true.
Proof.
  intros alloc r a p tree h H. unfold rtree_ok in H. unfold shown_t.
  destruct (tree_reading_c alloc a p tree) as [ws fi | |]; try discriminate H.
  destruct fi as [| | off w | off w | f]; try discriminate H.
  apply andb_prop in H. destruct H as [Hf H]. rewrite Hf.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s|]; [| discriminate H].
  destruct (pstk s) as [|t rr]; [discriminate H |].
  exists (penv s), (pmem s), (pglo s), t. split; [reflexivity | exact H].
Qed.

(* The list `find` gives starts with the instruction at the byte asked. *)
Lemma find_head : forall fuel a ns suf,
  find fuel a ns = Some suf -> exists n r, suf = n :: r /\ npos n = a.
Proof.
  induction fuel as [|f IH]; intros a ns suf H; cbn [find] in H; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  destruct (Nat.eqb (npos n) a) eqn:E.
  - injection H as <-. exists n, r. split; [reflexivity |]. apply Nat.eqb_eq. exact E.
  - destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                  | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
      try exact (IH a r suf H).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as ->. exact (IH a body suf Eb).
      * exact (IH a r suf H).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as ->. exact (IH a body suf Eb).
      * exact (IH a r suf H).
    + destruct (find f a thn) as [s0|] eqn:Et.
      * injection H as ->. exact (IH a thn suf Et).
      * destruct (find f a els) as [s1|] eqn:Ee.
        -- injection H as ->. exact (IH a els suf Ee).
        -- exact (IH a r suf H).
Qed.

Lemma npos_poss1 : forall n, In (npos n) (poss1 n).
Proof.
  intros n. destruct n; cbn [poss1 npos]; left; reflexivity.
Qed.

Lemma find_in : forall fuel a ns suf, find fuel a ns = Some suf -> In a (poss ns).
Proof.
  intros fuel a ns suf H.
  destruct (find_head fuel a ns suf H) as (n & r & -> & <-).
  apply (find_poss fuel (npos n) ns (n :: r) H).
  unfold poss. cbn [flat_map]. apply in_or_app. left. apply npos_poss1.
Qed.

(* A path the tree gives starts at a byte one of its instructions stands at. *)
Lemma shown_t_start : forall alloc r a p tree x,
  shown_t alloc r a p tree = Some x -> In a (poss tree).
Proof.
  intros alloc r a p tree x H. unfold shown_t, tree_reading_c in H.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate H].
  exact (find_in _ _ _ _ Ef).
Qed.

(* ── every path to a call, without looking each start up from the root ──

   `shown_t` looks its start up in the whole tree (`find`) and then checks
   that the call stands in the list found (`has`): both walk the tree, once
   per start, and the bytes are unary numbers. The kernel's own search below
   asks for every start within `W` bytes of every call. So it takes the
   starts off the tree in one walk: `ways` gives, furthest first, every
   instruction a path to byte `p` can start at with the list it heads -- in
   every list on the way down to `p`, the instructions before the one `p`
   stands in, and that one. `ways_complete`: that is every start `find` and
   `has` would let through. *)

(* What the path from the head of `suf` to the call at `p` shows. *)
Definition shown_from (alloc r : Z) (p : nat) (fuel : nat) (suf : list node) : option view :=
  match walk true alloc p fuel suf [] with
  | WFound ws (FCall f) =>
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

Fixpoint ways (fuel : nat) (p : nat) (ns : list node) : list (nat * list node) :=
  match fuel with
  | O => []
  | S f =>
      match ns with
      | [] => []
      | n :: r =>
          if Nat.eqb (npos n) p then [(npos n, ns)]
          else if inp p (poss1 n) then
            (npos n, ns)
            :: match n with
               | NBlock _ _ body => ways f p body
               | NLoop _ _ body => ways f p body
               | NIf _ _ _ thn els => if inp p (poss thn) then ways f p thn else ways f p els
               | _ => []
               end
          else (npos n, ns) :: ways f p r
      end
  end.

Lemma not_in_inp : forall p l, ~ In p l -> inp p l = false.
Proof.
  intros p l H. destruct (inp p l) eqn:E; [exfalso; exact (H (inp_in p l E)) | reflexivity].
Qed.

(* A list `find` gives for byte `a`, with byte `p` in it, is one of `ways`. *)
Lemma ways_complete : forall p fuel a ns suf,
  find fuel a ns = Some suf ->
  In p (poss suf) ->
  NoDup (poss ns) ->
  In (a, suf) (ways fuel p ns).
Proof.
  intros p. induction fuel as [|f IH]; intros a ns suf H Hp Hnd; cbn [find] in H; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  cbn [ways].
  destruct (Nat.eqb (npos n) a) eqn:Ea.
  { injection H as <-. apply Nat.eqb_eq in Ea. subst a.
    destruct (Nat.eqb (npos n) p); [left; reflexivity |].
    destruct (inp p (poss1 n)); left; reflexivity. }
  rewrite poss_cons in Hnd.
  pose proof (NoDup_app_remove_l _ _ Hnd) as Hr.
  pose proof (NoDup_app_remove_r _ _ Hnd) as Hn1.
  (* the list was found in what follows `n`: `p` is not in `n` *)
  assert (After : find f a r = Some suf -> In (a, suf) (ways (S f) p (n :: r))).
  { intro Hf. cbn [ways].
    pose proof (find_poss f a r suf Hf p Hp) as Hpr.
    assert (Hnot : ~ In p (poss1 n)).
    { intro Hin. exact (nodup_app_disj _ _ _ p Hnd Hin Hpr). }
    assert (E1 : Nat.eqb (npos n) p = false).
    { apply Nat.eqb_neq. intro E. apply Hnot. rewrite <- E. apply npos_poss1. }
    rewrite E1, (not_in_inp p _ Hnot). right. exact (IH a r suf Hf Hp Hr). }
  cbn [ways] in After.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    try exact (After H).
  - (* a block *)
    destruct (find f a body) as [s0|] eqn:Eb; [| exact (After H)].
    injection H as ->. cbn [npos poss1] in *.
    pose proof (find_poss f a body suf Eb p Hp) as Hpb.
    inversion Hn1 as [|x l Hx Hb]; subst.
    assert (E1 : Nat.eqb pos p = false).
    { apply Nat.eqb_neq. intro E. subst pos. exact (Hx Hpb). }
    rewrite E1. rewrite (in_inp p (pos :: flat_map poss1 body) (or_intror Hpb)).
    right. exact (IH a body suf Eb Hp Hb).
  - (* a loop *)
    destruct (find f a body) as [s0|] eqn:Eb; [| exact (After H)].
    injection H as ->. cbn [npos poss1] in *.
    pose proof (find_poss f a body suf Eb p Hp) as Hpb.
    inversion Hn1 as [|x l Hx Hb]; subst.
    assert (E1 : Nat.eqb pos p = false).
    { apply Nat.eqb_neq. intro E. subst pos. exact (Hx Hpb). }
    rewrite E1. rewrite (in_inp p (pos :: flat_map poss1 body) (or_intror Hpb)).
    right. exact (IH a body suf Eb Hp Hb).
  - (* an `if` *)
    cbn [npos poss1] in *.
    inversion Hn1 as [|x l Hx Hte]; subst.
    pose proof (NoDup_app_remove_r _ _ Hte) as Ht.
    pose proof (NoDup_app_remove_l _ _ Hte) as He.
    destruct (find f a thn) as [s0|] eqn:Et.
    + injection H as ->.
      pose proof (find_poss f a thn suf Et p Hp) as Hpt.
      assert (E1 : Nat.eqb pos p = false).
      { apply Nat.eqb_neq. intro E. subst pos. apply Hx. apply in_or_app. left. exact Hpt. }
      rewrite E1.
      rewrite (in_inp p (pos :: flat_map poss1 thn ++ flat_map poss1 els)
                 (or_intror (in_or_app _ _ _ (or_introl Hpt)))).
      rewrite (in_inp p (poss thn) Hpt).
      right. exact (IH a thn suf Et Hp Ht).
    + destruct (find f a els) as [s1|] eqn:Ee; [| exact (After H)].
      injection H as ->.
      pose proof (find_poss f a els suf Ee p Hp) as Hpe.
      assert (E1 : Nat.eqb pos p = false).
      { apply Nat.eqb_neq. intro E. subst pos. apply Hx. apply in_or_app. right. exact Hpe. }
      rewrite E1.
      rewrite (in_inp p (pos :: flat_map poss1 thn ++ flat_map poss1 els)
                 (or_intror (in_or_app _ _ _ (or_intror Hpe)))).
      assert (E2 : inp p (poss thn) = false).
      { apply not_in_inp. intro Hin. exact (nodup_app_disj _ _ _ p Hte Hin Hpe). }
      rewrite E2.
      right. exact (IH a els suf Ee Hp He).
Qed.

(* What `shown_t` shows from byte `a`, `shown_from` shows from one of `ways`. *)
Lemma shown_t_way : forall alloc r a p tree x,
  NoDup (poss tree) ->
  shown_t alloc r a p tree = Some x ->
  exists suf,
    In (a, suf) (ways (fuel_of tree) p tree)
    /\ shown_from alloc r p (fuel_of tree) suf = Some x.
Proof.
  intros alloc r a p tree x Hnd H. unfold shown_t, tree_reading_c in H.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate H].
  destruct (has p suf) eqn:Eh; [| discriminate H].
  exists suf. split.
  - exact (ways_complete p _ a tree suf Ef (has_in p suf Eh) Hnd).
  - unfold shown_from. exact H.
Qed.

(* Every path of the tree that ends in the call and starts within `W` bytes
   of its end, and what each shows. *)
Definition views_t (W : nat) (alloc : Z) (tree : list node) (call : nat * nat * Z) : list view :=
  let '(p, used, r) := call in
  flat_map (fun as_ =>
              if (fst as_ <=? p)%nat && (p + used - fst as_ <=? W)%nat then
                match shown_from alloc r p (fuel_of tree) (snd as_) with
                | Some x => [x]
                | None => []
                end
              else []) (ways (fuel_of tree) p tree).

(* The events the call may take: one that names nothing; one whose name
   stands for a holder some path shows; one that is a move the tree's path
   checks (`moved_tree1`). *)
Definition allowed_t (mvs : list (option (nat * nat))) (W : nat) (alloc : Z) (tree : list node)
                     (evs : list (option Z)) (call : nat * nat * Z) : list nat :=
  let vs := views_t W alloc tree call in
  filter (fun e =>
            match nth_error evs e with
            | Some None => true
            | Some (Some n) =>
                if existsb (rfits n) vs then true else moved_tree1 mvs alloc tree evs call e
            | None => false
            end) (seq 0 (length evs)).

Lemma allowed_t_complete : forall mvs W alloc tree evs call c,
  incb (poss tree) = true ->
  rel_tree1 mvs W alloc tree evs call c = true ->
  In (ev_of c) (allowed_t mvs W alloc tree evs call).
Proof.
  intros mvs W alloc tree evs [[p used] r] c Hinc H. unfold allowed_t.
  apply filter_In. unfold rel_tree1 in H.
  destruct c as [e h a | e | e]; cbn [ev_of].
  3: { pose proof H as Hm. unfold moved_tree1 in H.
       destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
       split.
       - apply in_seq. split; [lia |]. cbn [Nat.add].
         apply nth_error_Some. rewrite En. discriminate.
       - cbv beta. try rewrite En. cbv iota.
         destruct (existsb (rfits n) (views_t W alloc tree (p, used, r))); [reflexivity | exact Hm]. }
  - destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
    split.
    + apply in_seq. split; [lia |]. cbn [Nat.add].
      apply nth_error_Some. rewrite En. discriminate.
    + cbv beta. try rewrite En. cbv iota.
      apply andb_prop in H. destruct H as [H Hn].
      apply andb_prop in H. destruct H as [H Hw].
      apply andb_prop in H. destruct H as [Hnm Hap].
      destruct (rtree_shown alloc r a p tree h Hn) as (e' & m & g & t & Hsh & Hh).
      assert (Hex : existsb (rfits n) (views_t W alloc tree (p, used, r)) = true).
      { apply existsb_exists. exists (e', m, g, t).
        split; [| exact (rfits_complete h n e' m g t Hnm Hh)].
        destruct (shown_t_way alloc r a p tree _ (incb_nodup _ Hinc) Hsh) as (suf & Hway & Hfrom).
        unfold views_t. apply in_flat_map. exists (a, suf). split; [exact Hway |].
        cbn [fst snd]. rewrite Hap, Hw. cbn [andb]. rewrite Hfrom. left. reflexivity. }
      rewrite Hex. reflexivity.
  - destruct (nth_error evs e) as [[n|]|] eqn:En; try discriminate H.
    split.
    + apply in_seq. split; [lia |]. cbn [Nat.add].
      apply nth_error_Some. rewrite En. discriminate.
    + cbv beta. try rewrite En. reflexivity.
Qed.

(* ══ CALLS THE TREE GIVES DIFFERENT EVENTS ═════════════════════════════ *)

(* The tree lets no certificates share an event between the calls at `p` and
   `q`: they are one call, or the tree does not say they are apart. *)
Definition never_share (tree : list node) (p q : nat) : bool :=
  Nat.eqb p q
  || match apart_l (tfuel tree) tree p q with
     | Some _ => false
     | None => true
     end.

Lemma never_share_sound : forall tree p q cp cq,
  never_share tree p q = true -> share_ok tree p q cp cq = false.
Proof.
  intros tree p q cp cq H. unfold never_share in H. unfold share_ok.
  destruct (Nat.eqb p q); [reflexivity |]. cbn [orb negb andb] in *.
  destruct (apart_l (tfuel tree) tree p q); [discriminate H | reflexivity].
Qed.

(* `xs` number calls (their places in the list), each before the next ones,
   and no two of them may share an event. *)
Fixpoint together_t (tree : list node) (calls : list (nat * nat * Z)) (xs : list nat) : bool :=
  match xs with
  | [] => true
  | i :: r =>
      match nth_error calls i with
      | Some (p, _, _) =>
          forallb (fun j =>
                     (i <? j)%nat
                     && match nth_error calls j with
                        | Some (q, _, _) => never_share tree p q
                        | None => false
                        end) r
          && together_t tree calls r
      | None => false
      end
  end.

Definition allowed_all_t (mvs : list (option (nat * nat))) (W : nat) (alloc : Z) (tree : list node)
                         (evs : list (option Z)) (calls : list (nat * nat * Z)) (xs : list nat)
  : list nat :=
  nodup Nat.eq_dec
    (flat_map (fun i =>
                 match nth_error calls i with
                 | Some call => allowed_t mvs W alloc tree evs call
                 | None => []
                 end) xs).

(* The refusal: the calls `xs` need different events, and may take fewer
   events than they are. *)
Definition release_tree_none (mvs : list (option (nat * nat))) (W : nat) (alloc : Z) (tree : list node)
                             (evs : list (option Z)) (calls : list (nat * nat * Z)) (xs : list nat) : bool :=
  together_t tree calls xs
  && (length (allowed_all_t mvs W alloc tree evs calls xs) <? length xs)%nat.

Theorem release_tree_none_sound : forall mvs W alloc tree evs calls xs,
  incb (poss tree) = true ->
  release_tree_none mvs W alloc tree evs calls xs = true ->
  forall cs, release_on_tree mvs W alloc tree evs calls cs = false.
Proof.
  intros mvs W alloc tree evs calls xs Hinc Hnone cs.
  destruct (release_on_tree mvs W alloc tree evs calls cs) eqn:Hw; [exfalso | reflexivity].
  unfold release_on_tree in Hw. unfold release_tree_none in Hnone.
  apply andb_prop in Hw. destruct Hw as [Hok Hd].
  apply andb_prop in Hok. destruct Hok as [Hl Hf].
  apply Nat.eqb_eq in Hl.
  apply andb_prop in Hnone. destruct Hnone as [Ht Hn].
  apply Nat.ltb_lt in Hn.
  rewrite forallb_forall in Hf.
  set (evf := fun i => match nth_error cs i with Some c => ev_of c | None => O end).
  (* every call of `xs` has its certificate, and that takes an event the call may take *)
  assert (HA : forall ys, together_t tree calls ys = true ->
               forall i, In i ys ->
                 exists p u r c, nth_error calls i = Some (p, u, r) /\ nth_error cs i = Some c
                   /\ In (ev_of c) (allowed_t mvs W alloc tree evs (p, u, r))).
  { induction ys as [|i0 ys IH]; intros Hy i Hi; [destruct Hi |].
    cbn [together_t] in Hy.
    destruct (nth_error calls i0) as [[[p u] r]|] eqn:Ei0; [| discriminate Hy].
    apply andb_prop in Hy. destruct Hy as [_ Hy].
    destruct Hi as [Hi | Hi]; [subst i0 | exact (IH Hy i Hi)].
    assert (Hlt : (i < length cs)%nat).
    { rewrite <- Hl. apply nth_error_Some. rewrite Ei0. discriminate. }
    destruct (nth_error cs i) as [c|] eqn:Ec; [| apply nth_error_None in Ec; lia].
    exists p, u, r, c. split; [exact Ei0 |]. split; [reflexivity |].
    pose proof (nth_error_combine _ _ calls cs i (p, u, r) c Ei0 Ec) as Hc.
    apply nth_error_In in Hc.
    apply allowed_t_complete; [exact Hinc | exact (Hf _ Hc)]. }
  (* no two calls of `xs` take one event *)
  assert (HB : forall ys, together_t tree calls ys = true -> NoDup (map evf ys)).
  { induction ys as [|i ys IH]; intros Hy; [constructor |].
    pose proof (HA (i :: ys) Hy i (or_introl eq_refl)) as (p & u & r & c & Ei & Ec & _).
    cbn [together_t] in Hy. rewrite Ei in Hy.
    apply andb_prop in Hy. destruct Hy as [Hfar Hy].
    cbn [map]. constructor; [| exact (IH Hy)].
    intro Hin. apply in_map_iff in Hin. destruct Hin as (j & Hej & Hj).
    rewrite forallb_forall in Hfar. specialize (Hfar j Hj).
    apply andb_prop in Hfar. destruct Hfar as [Hij Hfar]. apply Nat.ltb_lt in Hij.
    pose proof (HA ys Hy j Hj) as (q & u' & r' & d & Ej & Ed & _).
    rewrite Ej in Hfar.
    unfold evf in Hej. rewrite Ec, Ed in Hej.
    pose proof (shares_nth tree (combine calls cs) i j p u r c q u' r' d Hd Hij
                  (nth_error_combine _ _ calls cs i (p, u, r) c Ei Ec)
                  (nth_error_combine _ _ calls cs j (q, u', r') d Ej Ed) Hej) as Hsh.
    rewrite (never_share_sound tree p q c d Hfar) in Hsh. discriminate Hsh. }
  assert (Hincl : incl (map evf xs) (allowed_all_t mvs W alloc tree evs calls xs)).
  { intros e He. apply in_map_iff in He. destruct He as (i & Hei & Hi).
    pose proof (HA xs Ht i Hi) as (p & u & r & c & Ei & Ec & Hal).
    unfold allowed_all_t. apply nodup_In. apply in_flat_map. exists i.
    split; [exact Hi |]. rewrite Ei. unfold evf in Hei. rewrite Ec in Hei. subst e. exact Hal. }
  pose proof (NoDup_incl_length (HB xs Ht) Hincl) as Hlen.
  rewrite length_map in Hlen. lia.
Qed.

Print Assumptions release_tree_none_sound.

(* ══ THE FRAME, WITH THE MODULE'S OWN SECTIONS ═════════════════════════

   The tree is the one the kernel reads for the body with the module's type,
   import and function sections; an answer is given only when it reads one,
   every instruction at a byte of its own. Which calls need an event is
   `rel_calls` of the same body. *)

Definition release_tree_frame (mvs : list (option (nat * nat))) (W : nat) (types imps funcs : list Z)
                              (alloc : Z) (rels : list Z) (body : list Z)
                              (evs : list (option Z)) (cs : list rcert) : bool :=
  let tree := tree_or_nil types imps funcs body in
  tree_read types imps funcs body
  && incb (poss tree)
  && match rel_calls (S (length body)) rels body O false [] with
     | Some calls => release_on_tree mvs W alloc tree evs calls cs
     | None => false
     end.

Definition release_tree_refused (mvs : list (option (nat * nat))) (W : nat) (types imps funcs : list Z)
                                (alloc : Z) (rels : list Z) (body : list Z)
                                (evs : list (option Z)) (xs : list nat) : bool :=
  let tree := tree_or_nil types imps funcs body in
  tree_read types imps funcs body
  && incb (poss tree)
  && match rel_calls (S (length body)) rels body O false [] with
     | Some calls => release_tree_none mvs W alloc tree evs calls xs
     | None => false
     end.

(* A frame refused on the tree: the kernel read a tree for the body, and no
   certificates make the tree's rule accept it. *)
Theorem release_tree_refused_sound : forall mvs W types imps funcs alloc rels body evs xs,
  release_tree_refused mvs W types imps funcs alloc rels body evs xs = true ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ incb (poss tree) = true
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ forall cs, release_on_tree mvs W alloc tree evs calls cs = false.
Proof.
  intros mvs W types imps funcs alloc rels body evs xs H.
  unfold release_tree_refused in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [H Hn].
  apply andb_prop in H. destruct H as [Hr Hinc].
  destruct (rel_calls (S (length body)) rels body O false []) as [calls|]; [| discriminate Hn].
  exists (tree_or_nil types imps funcs body), calls.
  split; [exact (tree_read_some types imps funcs body Hr) |].
  split; [exact Hinc |]. split; [reflexivity |].
  exact (release_tree_none_sound mvs W alloc _ evs calls xs Hinc Hn).
Qed.

Corollary release_tree_refused_frame : forall mvs W types imps funcs alloc rels body evs xs,
  release_tree_refused mvs W types imps funcs alloc rels body evs xs = true ->
  forall cs, release_tree_frame mvs W types imps funcs alloc rels body evs cs = false.
Proof.
  intros mvs W types imps funcs alloc rels body evs xs H cs.
  unfold release_tree_refused in H. unfold release_tree_frame. cbv zeta in *.
  apply andb_prop in H. destruct H as [H Hn].
  rewrite H. cbn [andb].
  apply andb_prop in H. destruct H as [_ Hinc].
  destruct (rel_calls (S (length body)) rels body O false []) as [calls|]; [| reflexivity].
  exact (release_tree_none_sound mvs W alloc _ evs calls xs Hinc Hn cs).
Qed.

(* An accepted frame: in every run of the tree the kernel read, each call is
   handed what its certificate says, and two calls given one event are apart
   as GuardApart.v's theorem says. *)
Theorem release_tree_frame_sound : forall mvs W types imps funcs alloc rels body evs cs,
  release_tree_frame mvs W types imps funcs alloc rels body evs cs = true ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ length calls = length cs
    /\ (forall i call c,
          nth_error calls i = Some call -> nth_error cs i = Some c -> says_tree mvs tree evs call c)
    /\ forall i j p u r c q u' r' d,
         (i < j)%nat ->
         nth_error (combine calls cs) i = Some ((p, u, r), c) ->
         nth_error (combine calls cs) j = Some ((q, u', r'), d) ->
         ev_of d = ev_of c ->
         exists w L,
           apart_l (tfuel tree) tree p q = Some (w, L)
           /\ forall uo bo Or fuel s tr o,
                run uo bo Or fuel tree s = (tr, o) ->
                forall t1 e1 x t2 e2 y t3,
                  tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                  (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
                  exists h z, In h L /\ In (h, z) t2.
Proof.
  intros mvs W types imps funcs alloc rels body evs cs H.
  unfold release_tree_frame in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [H Hok].
  apply andb_prop in H. destruct H as [Hr Hinc].
  destruct (rel_calls (S (length body)) rels body O false []) as [calls|]; [| discriminate Hok].
  exists (tree_or_nil types imps funcs body), calls.
  split; [exact (tree_read_some types imps funcs body Hr) |].
  split; [reflexivity |].
  exact (release_on_tree_sound mvs W alloc _ evs calls cs Hinc Hok).
Qed.

Print Assumptions release_tree_refused_sound.
Print Assumptions release_tree_frame_sound.

(* (Closed, about the tree the kernel reads out of a module's own bytes:
   GuardReleaseTreeClosed.v's `tree_refuses_intro`. It needs the module's
   sections and the proven allocator's files; this file does not.) *)

(* ══ WHAT THE TREE OFFERS EACH CALL ════════════════════════════════════

   Not part of any theorem: a search, for a proposer. Per call and per event
   of the record the call may take on the tree: the event, and how --
   `0` the event names nothing; `1` a path shows a holder the name stands for
   (the holder, and the byte the nearest such path starts at); `2` a moved
   credit the tree's path checks. Whatever is made of it is certificates, and
   `release_tree_frame` checks them like any others. *)

Definition holder_fit (n : Z) (x : view) : option rholder :=
  let '(e, m, g, t) := x in
  List.find (fun h => names h n && rheld h e m g t) (hcands n t).

(* A holder as three numbers: its kind (0 a local, 1 a word, 2 a global). *)
Definition hcode (h : rholder) : Z * Z * Z :=
  match h with
  | RLocal l => (0, l, 0)
  | RWord l off => (1, l, off)
  | RGlobal g => (2, g, 0)
  end.

Definition offers (mvs : list (option (nat * nat))) (W : nat) (alloc : Z) (tree : list node)
                  (evs : list (option Z)) (i : nat) (call : nat * nat * Z)
  : list (Z * Z * Z * Z * Z * Z * Z) :=
  let '(p, used, r) := call in
  (* the nearest start first *)
  let near := filter (fun as_ => (fst as_ <=? p)%nat && (p + used - fst as_ <=? W)%nat)
                     (rev (ways (fuel_of tree) p tree)) in
  let vs :=
    flat_map (fun as_ =>
                match shown_from alloc r p (fuel_of tree) (snd as_) with
                | Some x => [(fst as_, x)]
                | None => []
                end) near in
  flat_map (fun e =>
              match nth_error evs e with
              | Some None => [(Z.of_nat i, Z.of_nat e, 0, 0, 0, 0, 0)]
              | Some (Some n) =>
                  match List.find (fun ax => match holder_fit n (snd ax) with
                                             | Some _ => true
                                             | None => false
                                             end) vs with
                  | Some (a, x) =>
                      match holder_fit n x with
                      | Some h =>
                          let '(k, y, z) := hcode h in
                          [(Z.of_nat i, Z.of_nat e, 1, k, y, z, Z.of_nat a)]
                      | None => []
                      end
                  | None =>
                      if moved_tree1 mvs alloc tree evs (p, used, r) e
                      then [(Z.of_nat i, Z.of_nat e, 2, 0, 0, 0, 0)] else []
                  end
              | None => []
              end) (seq 0 (length evs)).

(* Every call of the frame (its place in the kernel's list, the event, the
   kind, the holder's three numbers, the path's first byte). *)
Definition frame_offers (mvs : list (option (nat * nat))) (W : nat) (types imps funcs : list Z)
                        (alloc : Z) (rels : list Z) (body : list Z) (evs : list (option Z))
  : list (Z * Z * Z * Z * Z * Z * Z) :=
  let tree := tree_or_nil types imps funcs body in
  match rel_calls (S (length body)) rels body O false [] with
  | Some calls =>
      flat_map (fun ic => offers mvs W alloc tree evs (fst ic) (snd ic))
               (combine (seq 0 (length calls)) calls)
  | None => []
  end.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════

   Types () -> () and (i32) -> (), no import, the frame's function of type 0
   and the release routine (function 1) of type 1 (GuardReleaseTree.v's). *)

(* `local.get 1 ; call 1 ; end`, the record holding one release of local 0:
   no path of the tree hands the call local 0. *)
Example the_tree_shows_no_release_of_another_local :
  release_tree_refused [] 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 [1]
    [32; 1; 16; 1; 11] [Some 0] [0%nat] = true.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; call 1 ; end`, one recorded release of local 0: accepted,
   and not refused. *)
Example the_tree_accepts_a_recorded_release :
  release_tree_frame [] 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 [1]
    [32; 0; 16; 1; 11] [Some 0] [RNamed 0 (RLocal 0) 0] = true
  /\ release_tree_refused [] 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 [1]
       [32; 0; 16; 1; 11] [Some 0] [0%nat] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* `local.get 0 ; call 1 ; local.get 0 ; call 1 ; end`, one recorded release:
   the two calls are not apart on the tree, and there is one event. *)
Example the_tree_refuses_a_doubled_release :
  release_tree_refused [] 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 [1]
    [32; 0; 16; 1; 32; 0; 16; 1; 11] [Some 0] [0%nat; 1%nat] = true.
Proof. vm_compute. reflexivity. Qed.

(* The doubled release on a way out (`... ; return ; end`): refused too. *)
Example the_tree_refuses_a_doubled_release_on_a_way_out :
  release_tree_refused [] 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 [1]
    [32; 0; 16; 1; 32; 0; 16; 1; 15; 11] [Some 0] [0%nat; 1%nat] = true.
Proof. vm_compute. reflexivity. Qed.

(* A body the kernel reads no tree for is not refused on the tree: there is
   no answer (the body ends without its `end`). *)
Example no_tree_no_refusal :
  release_tree_refused [] 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 [1]
    [32; 1; 16; 1] [Some 0] [0%nat] = false.
Proof. vm_compute. reflexivity. Qed.
