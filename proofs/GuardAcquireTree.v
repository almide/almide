(* Almide trust spine — the acquire rule asked of the function's TREE alone:
   what it accepts, and what it refuses.

   GuardAcquireNone.v's rule gives every named acquire of a frame's record a
   call of the rc_inc routine, shown by a window of the body's BYTES, and
   says when no certificates at all make it accept (`acquire_none`). Both
   are about windows of bytes. The theorems about runs are about the
   function's tree (GuardOwnTree.v's `release_adequate`, which is about what
   any call is handed, whatever routine it calls).

   Here both answers are about one rule, and that rule reads nothing but the
   tree:

     `acquire_on_tree`        every named acquire has a certificate -- a
                              holder its name stands for, a call of rc_inc,
                              and a path of the tree within `W` bytes that
                              hands the call that holder (`rtree_ok`) -- and
                              no two acquires take one call, unless the
                              record lists them as an alternative and their
                              paths start in the two arms of one `if`;

     `acquire_on_tree_sound`  then, in every run of the tree, each time the
                              run comes to an acquire's call with an operand
                              on its stack, the operand is the holder's value
                              in the state the run is in; and of two acquires
                              with one call, the run is not at both paths'
                              first bytes without the head of a loop that
                              holds both between;

     `acquire_tree_none`      the kernel takes every path the tree gives to
                              every rc_inc call within `W` bytes, collects the
                              calls each listed acquire may take, and finds
                              the listed acquires -- no two of them an
                              alternative -- may take fewer calls than they
                              are;

     `acquire_tree_none_sound`  then NO certificates make `acquire_on_tree`
                              accept.

   THE CLAUSE ABOUT TWO ACQUIRES AND ONE CALL IS EMPTY, and so is the second
   half of `acquire_on_tree_sound`. Two certificates may name one call only
   when their paths start in the two arms of one `if`; a certificate's path
   is a path of the list its first byte stands in (GuardWasmRef.v's `find`:
   the rest of that arm), so the call it reaches stands in that same arm;
   and no byte stands in both arms. No two certificates that both check
   name one call. On the tree an acquire's call is its own, and a frame in
   which the record's two alternative acquires go to ONE call after the
   `if` is neither accepted nor refused by this rule (the record's
   alternatives still weaken `acquire_tree_none`, which is the safe side).
   The clause is left as written, not proved empty: a path that leaves an
   arm is what would give it content.

   What it does NOT say. This rule has ONE kind of certificate. The frozen
   rule's second kind (a share taken on what another call handed back, two
   windows: `ATwo`) has no counterpart here: the tree's path passes a call
   leaving an unknown value, and says nothing of what the call returned. A
   frame that needs one is not accepted on the tree, and a refusal on the
   tree does not say the frozen rule refuses. A refusal is about this rule's
   certificates: it is not a run in which a share is not taken. Which calls
   are calls of rc_inc is the reading of the bytes (`inc_calls`), and the
   named acquires and the alternatives are the record's, as a tool read
   them. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardReleaseNone GuardAcquireNone GuardThrough
  GuardApart GuardReleaseTree GuardOwnTree GuardReleaseTreeNone.
Import ListNotations.
Open Scope Z_scope.

(* An acquire's holder as the release rule spells the same three kinds. *)
Definition rh (h : holder) : rholder :=
  match h with
  | HLocal l => RLocal l
  | HCell l off => RWord l off
  | HGlobal g => RGlobal g
  end.

Lemma held_rh : forall h e m g t, rheld (rh h) e m g t = held h e m g t.
Proof. intros [l | l off | x] e m g t; reflexivity. Qed.

(* ══ THE RULE ON THE TREE ══════════════════════════════════════════════ *)

(* A certificate: the holder, the byte the path starts at, the call (its
   place in the kernel's list of rc_inc calls). *)
Definition tcert : Type := (holder * nat * nat)%type.

Definition acert_tree (W : nat) (alloc inc : Z) (tree : list node) (calls : list (nat * nat))
                      (n : Z) (x : tcert) : bool :=
  let '(h, a, c) := x in
  match nth_error calls c with
  | Some (p, u) =>
      (a <=? p)%nat && (p + u - a <=? W)%nat
      && aname h n
      && rtree_ok alloc inc a p tree (rh h)
  | None => false
  end.

Fixpoint acerts_tree (W : nat) (alloc inc : Z) (tree : list node) (calls : list (nat * nat))
                     (E : list Z) (xs : list tcert) : bool :=
  match E, xs with
  | [], [] => true
  | n :: r, x :: s => acert_tree W alloc inc tree calls n x && acerts_tree W alloc inc tree calls r s
  | _, _ => false
  end.

(* Certificates number `i` and `j`: different calls, or a pair the record
   holds as an alternative whose paths start in the two arms of one `if`. *)
Definition ashare_t (tree : list node) (ps : list (nat * nat))
                    (i : nat) (x : tcert) (j : nat) (y : tcert) : bool :=
  let '(_, a1, c1) := x in
  let '(_, a2, c2) := y in
  negb (Nat.eqb c1 c2)
  || (pair_in i j ps
      && negb (Nat.eqb a1 a2)
      && match apart_l (tfuel tree) tree a1 a2 with
         | Some (false, _) => true
         | _ => false
         end).

Fixpoint ashares_from_t (tree : list node) (ps : list (nat * nat))
                        (i : nat) (x : tcert) (j : nat) (r : list tcert) : bool :=
  match r with
  | [] => true
  | y :: r' => ashare_t tree ps i x j y && ashares_from_t tree ps i x (S j) r'
  end.

Fixpoint ashares_t (tree : list node) (ps : list (nat * nat)) (i : nat) (xs : list tcert) : bool :=
  match xs with
  | [] => true
  | x :: r => ashares_from_t tree ps i x (S i) r && ashares_t tree ps (S i) r
  end.

Definition acquire_on_tree (W : nat) (alloc inc : Z) (tree : list node) (calls : list (nat * nat))
                           (E : list Z) (xs : list tcert) (ps : list (nat * nat)) : bool :=
  acerts_tree W alloc inc tree calls E xs && ashares_t tree ps O xs.

(* What a certificate says of its acquire, in every run of the tree. *)
Definition asays_tree (tree : list node) (calls : list (nat * nat)) (n : Z) (x : tcert) : Prop :=
  let '(h, a, c) := x in
  exists p u,
    nth_error calls c = Some (p, u)
    /\ aname h n = true
    /\ forall uo bo Or fuel s tr o,
         run uo bo Or fuel tree s = (tr, o) ->
         forall st, In (p, st) tr ->
         (1 <= length (cstk st))%nat ->
         exists v rest, cstk st = v :: rest /\ handed_in (rh h) st v.

Lemma acert_tree_says : forall W alloc inc tree calls n x,
  incb (poss tree) = true ->
  acert_tree W alloc inc tree calls n x = true -> asays_tree tree calls n x.
Proof.
  intros W alloc inc tree calls n [[h a] c] Hinc H. unfold acert_tree in H. unfold asays_tree.
  destruct (nth_error calls c) as [[p u]|]; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hok].
  apply andb_prop in H. destruct H as [_ Hn].
  exists p, u. split; [reflexivity |]. split; [exact Hn |].
  exact (release_adequate alloc inc a p tree (rh h) Hinc Hok).
Qed.

Lemma acerts_tree_forall2 : forall W alloc inc tree calls E xs,
  acerts_tree W alloc inc tree calls E xs = true ->
  Forall2 (fun n x => acert_tree W alloc inc tree calls n x = true) E xs.
Proof.
  intros W alloc inc tree calls. induction E as [|n r IH]; intros [|x s] H;
    cbn [acerts_tree] in H; try discriminate H.
  - constructor.
  - apply andb_prop in H. destruct H as [H1 H2]. constructor; [exact H1 | exact (IH s H2)].
Qed.

Lemma acerts_tree_nth : forall W alloc inc tree calls E xs i n,
  acerts_tree W alloc inc tree calls E xs = true ->
  nth_error E i = Some n ->
  exists x, nth_error xs i = Some x /\ acert_tree W alloc inc tree calls n x = true.
Proof.
  intros W alloc inc tree calls. induction E as [|n0 r IH]; intros [|x s] i n H Hn;
    cbn [acerts_tree] in H; try discriminate H.
  - destruct i; discriminate Hn.
  - apply andb_prop in H. destruct H as [H1 H2].
    destruct i as [|i]; cbn [nth_error] in *.
    + injection Hn as <-. exists x. split; [reflexivity | exact H1].
    + exact (IH s i n H2 Hn).
Qed.

Lemma ashares_from_nth : forall tree ps i x r j k y,
  ashares_from_t tree ps i x j r = true ->
  nth_error r k = Some y ->
  ashare_t tree ps i x (j + k) y = true.
Proof.
  intros tree ps i x r. induction r as [|y0 r IH]; intros j k y H Hk.
  - destruct k; discriminate Hk.
  - cbn [ashares_from_t] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct k as [|k]; cbn [nth_error] in Hk.
    + injection Hk as <-. replace (j + 0)%nat with j by lia. exact H1.
    + replace (j + S k)%nat with (S j + k)%nat by lia. exact (IH (S j) k y H2 Hk).
Qed.

Lemma ashares_nth : forall tree ps xs k i j x y,
  ashares_t tree ps k xs = true ->
  (i < j)%nat ->
  nth_error xs i = Some x ->
  nth_error xs j = Some y ->
  ashare_t tree ps (k + i) x (k + j) y = true.
Proof.
  intros tree ps xs. induction xs as [|x0 r IH]; intros k i j x y H Hij Hi Hj.
  - destruct i; discriminate Hi.
  - cbn [ashares_t] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct i as [|i]; cbn [nth_error] in Hi.
    + injection Hi as <-. destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      replace (k + 0)%nat with k by lia.
      replace (k + S j)%nat with (S k + j)%nat by lia.
      exact (ashares_from_nth tree ps k x0 r (S k) j y H1 Hj).
    + destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      replace (k + S i)%nat with (S k + i)%nat by lia.
      replace (k + S j)%nat with (S k + j)%nat by lia.
      apply (IH (S k) i j x y H2); [lia | exact Hi | exact Hj].
Qed.

Theorem acquire_on_tree_sound : forall W alloc inc tree calls E xs ps,
  incb (poss tree) = true ->
  acquire_on_tree W alloc inc tree calls E xs ps = true ->
  Forall2 (asays_tree tree calls) E xs
  /\ forall i j h1 a1 h2 a2 c,
       (i < j)%nat ->
       nth_error xs i = Some (h1, a1, c) ->
       nth_error xs j = Some (h2, a2, c) ->
       pair_in i j ps = true
       /\ exists L,
            apart_l (tfuel tree) tree a1 a2 = Some (false, L)
            /\ forall uo bo Or fuel s tr o,
                 run uo bo Or fuel tree s = (tr, o) ->
                 forall t1 e1 x t2 e2 y t3,
                   tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                   (e1 = a1 /\ e2 = a2) \/ (e1 = a2 /\ e2 = a1) ->
                   exists h z, In h L /\ In (h, z) t2.
Proof.
  intros W alloc inc tree calls E xs ps Hinc H. unfold acquire_on_tree in H.
  apply andb_prop in H. destruct H as [Hc Hs]. split.
  - pose proof (acerts_tree_forall2 W alloc inc tree calls E xs Hc) as HF.
    clear Hc Hs.
    induction HF as [|n x E' xs' Hx _ IH]; [constructor |].
    constructor; [| exact IH].
    exact (acert_tree_says W alloc inc tree calls n x Hinc Hx).
  - intros i j h1 a1 h2 a2 c Hij Hi Hj.
    pose proof (ashares_nth tree ps xs O i j _ _ Hs Hij Hi Hj) as Hsh.
    cbn [Nat.add] in Hsh. unfold ashare_t in Hsh.
    rewrite Nat.eqb_refl in Hsh. cbn [negb orb] in Hsh.
    apply andb_prop in Hsh. destruct Hsh as [Hsh Hap].
    apply andb_prop in Hsh. destruct Hsh as [Hp Hne].
    apply negb_true_iff in Hne. apply Nat.eqb_neq in Hne.
    split; [exact Hp |].
    destruct (apart_l (tfuel tree) tree a1 a2) as [[w L]|] eqn:Ea; [| discriminate Hap].
    destruct w; [discriminate Hap |].
    exists L. split; [reflexivity |].
    intros uo bo Or fuel s tr o Hr.
    exact (apart_run uo bo Or _ _ a1 a2 false L Ea (incb_nodup _ Hinc) Hne fuel s tr o Hr).
Qed.

Print Assumptions acquire_on_tree_sound.

(* ══ THE CALLS THE TREE LETS AN ACQUIRE TAKE ═══════════════════════════ *)

(* A path of the tree within `W` bytes of the call's end shows the call is
   handed a holder the name stands for. *)
Definition fits_t (W : nat) (alloc inc : Z) (tree : list node) (n : Z) (p u : nat) : bool :=
  existsb (fun as_ =>
             if (fst as_ <=? p)%nat && (p + u - fst as_ <=? W)%nat then
               match shown_from alloc inc p (fuel_of tree) (snd as_) with
               | Some x => afits n x
               | None => false
               end
             else false) (ways (fuel_of tree) p tree).

Definition aallowed_t (W : nat) (alloc inc : Z) (tree : list node) (calls : list (nat * nat))
                      (n : Z) : list nat :=
  filter (fun c =>
            match nth_error calls c with
            | Some (p, u) => fits_t W alloc inc tree n p u
            | None => false
            end) (seq 0 (length calls)).

Lemma aallowed_t_complete : forall W alloc inc tree calls n h a c,
  incb (poss tree) = true ->
  acert_tree W alloc inc tree calls n (h, a, c) = true ->
  In c (aallowed_t W alloc inc tree calls n).
Proof.
  intros W alloc inc tree calls n h a c Hinc H. unfold aallowed_t. apply filter_In.
  unfold acert_tree in H.
  destruct (nth_error calls c) as [[p u]|] eqn:Ec; [| discriminate H].
  split.
  - apply in_seq. split; [lia |]. cbn [Nat.add].
    apply nth_error_Some. rewrite Ec. discriminate.
  - cbv beta. try rewrite Ec. cbv iota.
    apply andb_prop in H. destruct H as [H Hok].
    apply andb_prop in H. destruct H as [H Hn].
    destruct (rtree_shown alloc inc a p tree (rh h) Hok) as (e & m & g & t & Hsh & Hh).
    rewrite held_rh in Hh.
    destruct (shown_t_way alloc inc a p tree _ (incb_nodup _ Hinc) Hsh) as (suf & Hway & Hfrom).
    unfold fits_t. apply existsb_exists. exists (a, suf). split; [exact Hway |].
    cbn [fst snd]. rewrite H. rewrite Hfrom. exact (afits_complete h n e m g t Hn Hh).
Qed.

Definition aallowed_all_t (W : nat) (alloc inc : Z) (tree : list node) (calls : list (nat * nat))
                          (E : list Z) (xs : list nat) : list nat :=
  nodup Nat.eq_dec
    (flat_map (fun i =>
                 match nth_error E i with
                 | Some n => aallowed_t W alloc inc tree calls n
                 | None => []
                 end) xs).

(* The refusal: the acquires `xs` need different calls (no two of them are
   listed as an alternative), and may take fewer calls than they are. *)
Definition acquire_tree_none (W : nat) (alloc inc : Z) (tree : list node) (calls : list (nat * nat))
                             (E : list Z) (ps : list (nat * nat)) (xs : list nat) : bool :=
  alone ps xs
  && forallb (fun i => (i <? length E)%nat) xs
  && (length (aallowed_all_t W alloc inc tree calls E xs) <? length xs)%nat.

Theorem acquire_tree_none_sound : forall W alloc inc tree calls E ps xs,
  incb (poss tree) = true ->
  acquire_tree_none W alloc inc tree calls E ps xs = true ->
  forall cs, acquire_on_tree W alloc inc tree calls E cs ps = false.
Proof.
  intros W alloc inc tree calls E ps xs Hinc Hnone cs.
  destruct (acquire_on_tree W alloc inc tree calls E cs ps) eqn:Hw; [exfalso | reflexivity].
  unfold acquire_on_tree in Hw. unfold acquire_tree_none in Hnone.
  apply andb_prop in Hw. destruct Hw as [Hok Hsh].
  apply andb_prop in Hnone. destruct Hnone as [Hnone Hn].
  apply andb_prop in Hnone. destruct Hnone as [Hal Hin].
  apply Nat.ltb_lt in Hn. rewrite forallb_forall in Hin.
  set (cf := fun i => match nth_error cs i with Some x => snd x | None => O end).
  (* every acquire of `xs` has its certificate *)
  assert (HA : forall i, In i xs ->
                 exists n x,
                   nth_error E i = Some n /\ nth_error cs i = Some x
                   /\ acert_tree W alloc inc tree calls n x = true).
  { intros i Hi. specialize (Hin i Hi). apply Nat.ltb_lt in Hin.
    destruct (nth_error E i) as [n|] eqn:En; [| apply nth_error_None in En; lia].
    destruct (acerts_tree_nth W alloc inc tree calls E cs i n Hok En) as (x & Ex & Hx).
    exists n, x. split; [reflexivity |]. split; [exact Ex | exact Hx]. }
  (* no two acquires of `xs` take one call *)
  assert (HB : forall ys, incl ys xs -> alone ps ys = true -> NoDup (map cf ys)).
  { induction ys as [|i ys IH]; intros Hsub Hy; [constructor |].
    cbn [alone] in Hy. apply andb_prop in Hy. destruct Hy as [Hfar Hy].
    cbn [map]. constructor; [| apply IH; [intros z Hz; apply Hsub; right; exact Hz | exact Hy]].
    intro Hmem. apply in_map_iff in Hmem. destruct Hmem as (j & Hej & Hj).
    rewrite forallb_forall in Hfar. specialize (Hfar j Hj).
    apply andb_prop in Hfar. destruct Hfar as [Hij Hpair].
    apply Nat.ltb_lt in Hij. apply negb_true_iff in Hpair.
    destruct (HA i (Hsub i (or_introl eq_refl))) as (n & x & _ & Ex & _).
    destruct (HA j (Hsub j (or_intror Hj))) as (n' & y & _ & Ey & _).
    unfold cf in Hej. rewrite Ex, Ey in Hej.
    pose proof (ashares_nth tree ps cs O i j x y Hsh Hij Ex Ey) as Hs.
    cbn [Nat.add] in Hs. unfold ashare_t in Hs.
    destruct x as [[h1 a1] c1]. destruct y as [[h2 a2] c2]. cbn [snd] in Hej. subst c2.
    rewrite Nat.eqb_refl, Hpair in Hs. discriminate Hs. }
  assert (Hincl : incl (map cf xs) (aallowed_all_t W alloc inc tree calls E xs)).
  { intros c Hc. apply in_map_iff in Hc. destruct Hc as (i & Hci & Hi).
    destruct (HA i Hi) as (n & x & En & Ex & Hx).
    unfold aallowed_all_t. apply nodup_In. apply in_flat_map. exists i.
    split; [exact Hi |]. rewrite En. unfold cf in Hci. rewrite Ex in Hci. subst c.
    destruct x as [[h a] c]. cbn [snd].
    exact (aallowed_t_complete W alloc inc tree calls n h a c Hinc Hx). }
  pose proof (NoDup_incl_length (HB xs (incl_refl xs) Hal) Hincl) as Hlen.
  rewrite length_map in Hlen. lia.
Qed.

Print Assumptions acquire_tree_none_sound.

(* ══ THE FRAME, WITH THE MODULE'S OWN SECTIONS ═════════════════════════

   The tree is the one the kernel reads for the body with the module's type,
   import and function sections; an answer is given only when it reads one,
   every instruction at a byte of its own. The rc_inc calls are `inc_calls`
   of the same body. *)

Definition acquire_tree_frame (W : nat) (types imps funcs : list Z) (alloc inc : Z) (body : list Z)
                              (E : list Z) (xs : list tcert) (ps : list (nat * nat)) : bool :=
  let tree := tree_or_nil types imps funcs body in
  tree_read types imps funcs body
  && incb (poss tree)
  && match inc_calls (S (length body)) inc body O with
     | Some calls => acquire_on_tree W alloc inc tree calls E xs ps
     | None => false
     end.

Definition acquire_tree_refused (W : nat) (types imps funcs : list Z) (alloc inc : Z) (body : list Z)
                                (E : list Z) (ps : list (nat * nat)) (xs : list nat) : bool :=
  let tree := tree_or_nil types imps funcs body in
  tree_read types imps funcs body
  && incb (poss tree)
  && match inc_calls (S (length body)) inc body O with
     | Some calls => acquire_tree_none W alloc inc tree calls E ps xs
     | None => false
     end.

Theorem acquire_tree_refused_sound : forall W types imps funcs alloc inc body E ps xs,
  acquire_tree_refused W types imps funcs alloc inc body E ps xs = true ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ incb (poss tree) = true
    /\ inc_calls (S (length body)) inc body O = Some calls
    /\ forall cs, acquire_on_tree W alloc inc tree calls E cs ps = false.
Proof.
  intros W types imps funcs alloc inc body E ps xs H.
  unfold acquire_tree_refused in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [H Hn].
  apply andb_prop in H. destruct H as [Hr Hinc].
  destruct (inc_calls (S (length body)) inc body O) as [calls|]; [| discriminate Hn].
  exists (tree_or_nil types imps funcs body), calls.
  split; [exact (tree_read_some types imps funcs body Hr) |].
  split; [exact Hinc |]. split; [reflexivity |].
  exact (acquire_tree_none_sound W alloc inc _ calls E ps xs Hinc Hn).
Qed.

Corollary acquire_tree_refused_frame : forall W types imps funcs alloc inc body E ps xs,
  acquire_tree_refused W types imps funcs alloc inc body E ps xs = true ->
  forall cs, acquire_tree_frame W types imps funcs alloc inc body E cs ps = false.
Proof.
  intros W types imps funcs alloc inc body E ps xs H cs.
  unfold acquire_tree_refused in H. unfold acquire_tree_frame. cbv zeta in *.
  apply andb_prop in H. destruct H as [H Hn].
  rewrite H. cbn [andb].
  apply andb_prop in H. destruct H as [_ Hinc].
  destruct (inc_calls (S (length body)) inc body O) as [calls|]; [| reflexivity].
  exact (acquire_tree_none_sound W alloc inc _ calls E ps xs Hinc Hn cs).
Qed.

Theorem acquire_tree_frame_sound : forall W types imps funcs alloc inc body E xs ps,
  acquire_tree_frame W types imps funcs alloc inc body E xs ps = true ->
  exists tree calls,
    tree_of types imps funcs body = Some tree
    /\ inc_calls (S (length body)) inc body O = Some calls
    /\ Forall2 (asays_tree tree calls) E xs
    /\ forall i j h1 a1 h2 a2 c,
         (i < j)%nat ->
         nth_error xs i = Some (h1, a1, c) ->
         nth_error xs j = Some (h2, a2, c) ->
         pair_in i j ps = true
         /\ exists L,
              apart_l (tfuel tree) tree a1 a2 = Some (false, L)
              /\ forall uo bo Or fuel s tr o,
                   run uo bo Or fuel tree s = (tr, o) ->
                   forall t1 e1 x t2 e2 y t3,
                     tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                     (e1 = a1 /\ e2 = a2) \/ (e1 = a2 /\ e2 = a1) ->
                     exists h z, In h L /\ In (h, z) t2.
Proof.
  intros W types imps funcs alloc inc body E xs ps H.
  unfold acquire_tree_frame in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [H Hok].
  apply andb_prop in H. destruct H as [Hr Hinc].
  destruct (inc_calls (S (length body)) inc body O) as [calls|]; [| discriminate Hok].
  exists (tree_or_nil types imps funcs body), calls.
  split; [exact (tree_read_some types imps funcs body Hr) |].
  split; [reflexivity |].
  exact (acquire_on_tree_sound W alloc inc _ calls E xs ps Hinc Hok).
Qed.

Print Assumptions acquire_tree_refused_sound.
Print Assumptions acquire_tree_frame_sound.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════

   Types () -> () and (i32) -> (), no import, the frame's function of type 0
   and the rc_inc routine (function 1) of type 1. *)

(* `local.get 3 ; call 1 ; local.get 3 ; drop ; end`, the record holding one
   acquire on local 3. *)
Example the_tree_accepts_a_recorded_acquire :
  acquire_tree_frame 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 1
    [32; 3; 16; 1; 32; 3; 26; 11] [3] [(HLocal 3, 0%nat, 0%nat)] [] = true
  /\ acquire_tree_refused 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 1
       [32; 3; 16; 1; 32; 3; 26; 11] [3] [] [0%nat] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* The same bytes handing the call local 4: no path of the tree hands it
   local 3. *)
Example the_tree_shows_no_acquire_on_another_local :
  acquire_tree_refused 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 1
    [32; 4; 16; 1; 32; 3; 26; 11] [3] [] [0%nat] = true.
Proof. vm_compute. reflexivity. Qed.

(* The call dropped (`drop ; nop` in its place): the acquire may take no call. *)
Example the_tree_has_no_call_for_a_dropped_acquire :
  acquire_tree_refused 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 1
    [32; 3; 26; 1; 32; 3; 26; 11] [3] [] [0%nat] = true.
Proof. vm_compute. reflexivity. Qed.

(* Two acquires on local 3 and one call: each may take it, both cannot. *)
Example two_acquires_and_one_call_on_the_tree :
  acquire_tree_refused 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 1
    [32; 3; 16; 1; 32; 3; 26; 11] [3; 3] [] [0%nat; 1%nat] = true
  /\ acquire_tree_refused 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 1
       [32; 3; 16; 1; 32; 3; 26; 11] [3; 3] [] [0%nat] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* A body the kernel reads no tree for is not refused on the tree. *)
Example no_tree_no_acquire_refusal :
  acquire_tree_refused 64 [2; 96; 0; 0; 96; 1; 127; 0] [0] [2; 0; 1] 7 1
    [32; 4; 16; 1] [3] [] [0%nat] = false.
Proof. vm_compute. reflexivity. Qed.
