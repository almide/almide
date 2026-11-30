(* Almide trust spine — the release rule's shared events, on the function's
   tree.

   GuardRelease.v lets two release calls take one recorded event when its
   walk over the body's bytes says they are `apart`. That walk has no
   theorem. GuardApart.v asks the same of the function's tree and proves
   what the answer means in every run of the reference semantics.

   This file makes the tree's answer part of the frozen rule:

     `release_tree`    every two calls the certificates give one event are
                       apart as GuardApart.v's `apart_l` reads the tree the
                       kernel makes from the module's own sections; and when
                       they are apart by a way out and both are handed what
                       one local holds, no instruction from where the two
                       ways part (`fork_l`) to the later call assigns that
                       local;

     `release_frame_t` GuardReleaseNone.v's `release_frame`, and that;

     `release_shared_apart`
                       then, in every run of the function's tree, between a
                       time the run is at one of two calls that share an
                       event and a later time it is at the other, the run
                       comes to the head of a loop that holds both; and with
                       no such loop it does not come to both.

   A frame GuardReleaseNone.v's `release_refused` refuses is refused here
   too (`release_refused_t`): the rule here accepts no more.

   What it does NOT say. The condition on the local is computed and has NO
   THEOREM: it is meant to keep a way out's release and the later one from
   being releases of two different values under one name, and no statement
   about a run says it does. It says nothing when a holder is a word of a
   block, a global, or the event names nothing. And the rule reads NAMES,
   not values, with or without sharing: `local.set 0` of another value and
   then a release of local 0 is a release "of local 0" to it. That the record's one event stands for one release a turn of a
   loop is how the record is read, not a theorem. The reference run is this
   development's own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardReleaseNone GuardApart.
Import ListNotations.
Open Scope Z_scope.

(* The instructions of the tree that are not control, each with its byte. *)
Fixpoint plains1 (n : node) : list (nat * plain) :=
  match n with
  | NPlain p i => [(p, i)]
  | NBlock _ _ body => flat_map plains1 body
  | NLoop _ _ body => flat_map plains1 body
  | NIf _ _ _ thn els => flat_map plains1 thn ++ flat_map plains1 els
  | _ => []
  end.

(* An instruction between bytes `p` and `q` assigns local `l`. *)
Definition sets_between (tree : list node) (l : Z) (p q : nat) : bool :=
  existsb (fun x =>
             (p <? fst x)%nat && (fst x <? q)%nat
             && match snd x with
                | QSet y | QTee y => y =? l
                | _ => false
                end) (flat_map plains1 tree).

(* Fuel for `apart_l`: it spends one unit a list element and one a block. *)
Definition tfuel (tree : list node) : nat := S (S (2 * length (poss tree))).

(* Where two calls PART: the byte of the outermost node that holds one of
   `p`, `q` and not the other (the `if` or block whose way out one of them
   stands on; the call itself when both stand in one list). Both ways run
   through that node, and what a local holds there is what both would be
   handed if nothing after it assigned the local. *)
Fixpoint fork_l (k : nat) (ns : list node) (p q : nat) : option nat :=
  match k with
  | O => None
  | S k' =>
      match ns with
      | [] => None
      | n :: r =>
          if inp p (poss1 n) && inp q (poss1 n) then
            match n with
            | NBlock _ _ body => fork_l k' body p q
            | NLoop _ _ body => fork_l k' body p q
            | NIf _ _ _ thn els =>
                if inp p (poss thn) && inp q (poss thn) then fork_l k' thn p q
                else if inp p (poss els) && inp q (poss els) then fork_l k' els p q
                else None
            | _ => None
            end
          else if inp p (poss1 n) || inp q (poss1 n) then Some (npos n)
          else fork_l k' r p q
      end
  end.

(* Two calls (at bytes `p` and `q`) with one event. Apart by a way out and
   both handed what one local holds: no instruction from where they part to
   the later of the two assigns that local. (Looking only BETWEEN the two
   calls would miss an assignment inside the way out's own arm, before its
   call: `a_local_assigned_on_the_way_out` below.) *)
Definition share_ok (tree : list node) (p q : nat) (cp cq : rcert) : bool :=
  negb (Nat.eqb p q)
  && match apart_l (tfuel tree) tree p q with
     | Some (false, _) => true
     | Some (true, _) =>
         match cp, cq with
         | RNamed _ (RLocal l) _, RNamed _ (RLocal l') _ =>
             match fork_l (tfuel tree) tree p q with
             | Some c =>
                 negb (sets_between tree l c (Nat.max p q))
                 && negb (sets_between tree l' c (Nat.max p q))
             | None => false
             end
         | _, _ => true
         end
     | None => false
     end.

Lemma share_ok_apart : forall tree p q cp cq,
  share_ok tree p q cp cq = true ->
  p <> q /\ exists w L, apart_l (tfuel tree) tree p q = Some (w, L).
Proof.
  intros tree p q cp cq H. unfold share_ok in H.
  apply andb_prop in H. destruct H as [Hne H].
  apply negb_true_iff in Hne. apply Nat.eqb_neq in Hne.
  split; [exact Hne |].
  destruct (apart_l (tfuel tree) tree p q) as [[w L]|]; [| discriminate H].
  exists w, L. reflexivity.
Qed.

Fixpoint shares_from (tree : list node) (p : nat) (cp : rcert)
                     (rest : list ((nat * nat * Z) * rcert)) : bool :=
  match rest with
  | [] => true
  | ((q, _, _), cq) :: r =>
      (if Nat.eqb (ev_of cq) (ev_of cp) then share_ok tree p q cp cq else true)
      && shares_from tree p cp r
  end.

Fixpoint shares (tree : list node) (xs : list ((nat * nat * Z) * rcert)) : bool :=
  match xs with
  | [] => true
  | ((p, _, _), c) :: r => shares_from tree p c r && shares tree r
  end.

Lemma shares_from_nth : forall tree p cp rest k q u r d,
  shares_from tree p cp rest = true ->
  nth_error rest k = Some ((q, u, r), d) ->
  ev_of d = ev_of cp ->
  share_ok tree p q cp d = true.
Proof.
  intros tree p cp rest.
  induction rest as [|[[[q0 u0] r0] c0] rest IH]; intros k q u r d H Hn He.
  - destruct k; discriminate Hn.
  - cbn [shares_from] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct k as [|k]; cbn [nth_error] in Hn.
    + injection Hn as Eq Eu Er Ec. subst q0 u0 r0 c0.
      rewrite He, Nat.eqb_refl in H1. exact H1.
    + exact (IH k q u r d H2 Hn He).
Qed.

Lemma shares_nth : forall tree xs i j p u r c q u' r' d,
  shares tree xs = true ->
  (i < j)%nat ->
  nth_error xs i = Some ((p, u, r), c) ->
  nth_error xs j = Some ((q, u', r'), d) ->
  ev_of d = ev_of c ->
  share_ok tree p q c d = true.
Proof.
  intros tree xs.
  induction xs as [|[[[p0 u0] r0] c0] xs IH]; intros i j p u r c q u' r' d H Hij Hi Hj He.
  - destruct i; discriminate Hi.
  - cbn [shares] in H. apply andb_prop in H. destruct H as [H1 H2].
    destruct i as [|i]; cbn [nth_error] in Hi.
    + injection Hi as Eq Eu Er Ec. subst p0 u0 r0 c0.
      destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      exact (shares_from_nth tree p c xs j q u' r' d H1 Hj He).
    + destruct j as [|j]; [lia |]. cbn [nth_error] in Hj.
      apply (IH i j p u r c q u' r' d H2); [lia | exact Hi | exact Hj | exact He].
Qed.

(* The tree's side of the rule, with the module's own sections. *)
Definition release_tree (types imps funcs : list Z) (rels : list Z) (body : list Z)
                        (cs : list rcert) : bool :=
  let tree := tree_or_nil types imps funcs body in
  incb (poss tree)
  && match rel_calls (S (length body)) rels body O false [] with
     | Some calls => shares tree (combine calls cs)
     | None => false
     end.

(* The frozen rule: GuardReleaseNone.v's frame, and the tree's answer for
   every shared event. *)
Definition release_frame_t (mvs : list (option (nat * nat))) (W : nat) (types imps funcs : list Z) (alloc : Z)
                           (rels : list Z)
                           (body : list Z) (evs : list (option Z)) (cs : list rcert) : bool :=
  if release_frame mvs W types imps funcs alloc rels body evs cs
  then release_tree types imps funcs rels body cs
  else false.

Theorem release_frame_t_frame : forall mvs W types imps funcs alloc rels body evs cs,
  release_frame_t mvs W types imps funcs alloc rels body evs cs = true ->
  release_frame mvs W types imps funcs alloc rels body evs cs = true
  /\ release_tree types imps funcs rels body cs = true.
Proof.
  intros mvs W types imps funcs alloc rels body evs cs H. unfold release_frame_t in H.
  destruct (release_frame mvs W types imps funcs alloc rels body evs cs); [| discriminate H].
  split; [reflexivity | exact H].
Qed.

(* A refused frame is refused by this rule too. *)
Theorem release_refused_t : forall mvs W types imps funcs alloc rels body evs xs,
  release_refused mvs W types imps funcs alloc rels body evs xs = true ->
  forall cs, release_frame_t mvs W types imps funcs alloc rels body evs cs = false.
Proof.
  intros mvs W types imps funcs alloc rels body evs xs H cs. unfold release_frame_t.
  rewrite (release_refused_sound mvs W types imps funcs alloc rels body evs xs H cs). reflexivity.
Qed.

(* Two calls the certificates give one event: in every run of the function's
   tree, between a time the run is at one and a later time it is at the
   other, it is at the head of a loop that holds both. *)
Theorem release_shared_apart : forall types imps funcs rels body cs,
  release_tree types imps funcs rels body cs = true ->
  exists calls,
    rel_calls (S (length body)) rels body O false [] = Some calls
    /\ forall i j p u r c q u' r' d,
         (i < j)%nat ->
         nth_error (combine calls cs) i = Some ((p, u, r), c) ->
         nth_error (combine calls cs) j = Some ((q, u', r'), d) ->
         ev_of d = ev_of c ->
         exists w L,
           apart_l (tfuel (tree_or_nil types imps funcs body)) (tree_or_nil types imps funcs body) p q
           = Some (w, L)
           /\ (forall h, In h L ->
                 exists b, loop_in (tree_or_nil types imps funcs body) h b
                           /\ In p (poss b) /\ In q (poss b))
           /\ forall uo bo Or fuel s tr o,
                run uo bo Or fuel (tree_or_nil types imps funcs body) s = (tr, o) ->
                forall t1 e1 x t2 e2 y t3,
                  tr = t1 ++ (e1, x) :: t2 ++ (e2, y) :: t3 ->
                  (e1 = p /\ e2 = q) \/ (e1 = q /\ e2 = p) ->
                  exists h z, In h L /\ In (h, z) t2.
Proof.
  intros types imps funcs rels body cs H. unfold release_tree in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [Hinc H].
  destruct (rel_calls (S (length body)) rels body O false []) as [calls|]; [| discriminate H].
  exists calls. split; [reflexivity |].
  intros i j p u r c q u' r' d Hij Hi Hj He.
  pose proof (shares_nth _ _ i j p u r c q u' r' d H Hij Hi Hj He) as Hs.
  destruct (share_ok_apart _ p q c d Hs) as (Hne & w & L & Ha).
  exists w, L. split; [exact Ha |]. split.
  - exact (proj1 (apart_heads _) _ p q w L Ha).
  - intros uo bo Or fuel s tr o Hr.
    exact (apart_run uo bo Or _ _ p q w L Ha (incb_nodup _ Hinc) Hne fuel s tr o Hr).
Qed.

(* With no loop that holds both, no run comes to both. *)
Corollary release_shared_never : forall types imps funcs rels body cs,
  release_tree types imps funcs rels body cs = true ->
  forall calls, rel_calls (S (length body)) rels body O false [] = Some calls ->
  forall i j p u r c q u' r' d,
    (i < j)%nat ->
    nth_error (combine calls cs) i = Some ((p, u, r), c) ->
    nth_error (combine calls cs) j = Some ((q, u', r'), d) ->
    ev_of d = ev_of c ->
    forall w,
      apart_l (tfuel (tree_or_nil types imps funcs body)) (tree_or_nil types imps funcs body) p q
      = Some (w, []) ->
      forall uo bo Or fuel s tr o,
        run uo bo Or fuel (tree_or_nil types imps funcs body) s = (tr, o) ->
        forall x y, In (p, x) tr -> In (q, y) tr -> False.
Proof.
  intros types imps funcs rels body cs H calls Hc i j p u r c q u' r' d Hij Hi Hj He w Ha
         uo bo Or fuel s tr o Hr.
  unfold release_tree in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [Hinc H]. rewrite Hc in H.
  pose proof (shares_nth _ _ i j p u r c q u' r' d H Hij Hi Hj He) as Hs.
  destruct (share_ok_apart _ p q c d Hs) as (Hne & _).
  exact (apart_never uo bo Or _ _ p q w Ha (incb_nodup _ Hinc) Hne fuel s tr o Hr).
Qed.

Print Assumptions release_shared_apart.
Print Assumptions release_shared_never.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════

   Types () -> () and (i32) -> (), no import, the frame's function of type 0
   and the release routine (function 1) of type 1. *)

(* `local.get 0 ; call 1 ; local.get 0 ; call 1 ; return ; end`, one
   recorded release: two releases on one way out. The tree refuses, and so
   does the frozen rule. *)
Example two_releases_on_one_way_out :
  release_tree [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] [1]
    [ 32; 0; 16; 1; 32; 0; 16; 1; 15; 11 ]
    [ RNamed 0%nat (RLocal 0) 0%nat; RNamed 0%nat (RLocal 0) 4%nat ] = false
  /\ release_frame_t [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 0; 16; 1; 32; 0; 16; 1; 15; 11 ] [ Some 0 ]
       [ RNamed 0%nat (RLocal 0) 0%nat; RNamed 0%nat (RLocal 0) 4%nat ] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* `local.get 1 ; if ; local.get 0 ; call 1 ; return ; end ; local.get 0 ;
   call 1 ; end`: the release on the way out and the one after share. *)
Example a_release_on_a_way_out_and_the_one_after :
  release_frame_t [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 1; 4; 64; 32; 0; 16; 1; 15; 11; 32; 0; 16; 1; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 4%nat; RNamed 0%nat (RLocal 0) 10%nat ] = true.
Proof. vm_compute. reflexivity. Qed.

(* The same with `i32.const 0 ; local.set 0` between the two: the later call
   releases another value under the same name. Not shared. *)
Example not_when_the_local_is_assigned_between :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 1; 4; 64; 32; 0; 16; 1; 15; 11; 65; 0; 33; 0; 32; 0; 16; 1; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 4%nat; RNamed 0%nat (RLocal 0) 14%nat ] = true
  /\ release_frame_t [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 1; 4; 64; 32; 0; 16; 1; 15; 11; 65; 0; 33; 0; 32; 0; 16; 1; 11 ] [ Some 0 ]
       [ RNamed 0%nat (RLocal 0) 4%nat; RNamed 0%nat (RLocal 0) 14%nat ] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* The assignment INSIDE the way out, before its call: `local.get 1 ; if ;
   local.get 2 ; local.set 0 ; local.get 0 ; call 1 ; return ; end ;
   local.get 0 ; call 1 ; end`. On the way out the release "of local 0" is
   of what local 2 held. No instruction BETWEEN the two calls assigns local
   0; one between where they part (the `if`, byte 2) and the later call
   does. The walk over the bytes shares; the tree does not. *)
Example a_local_assigned_on_the_way_out :
  release_frame [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 32; 1; 4; 64; 32; 2; 33; 0; 32; 0; 16; 1; 15; 11; 32; 0; 16; 1; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 8%nat; RNamed 0%nat (RLocal 0) 14%nat ] = true
  /\ release_frame_t [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
       [ 32; 1; 4; 64; 32; 2; 33; 0; 32; 0; 16; 1; 15; 11; 32; 0; 16; 1; 11 ] [ Some 0 ]
       [ RNamed 0%nat (RLocal 0) 8%nat; RNamed 0%nat (RLocal 0) 14%nat ] = false.
Proof. split; vm_compute; reflexivity. Qed.

(* The two arms of an `if`, inside a loop: `loop ; local.get 1 ; if ;
   local.get 0 ; call 1 ; else ; local.get 0 ; call 1 ; end ; br 0 ; end ;
   end`. Shared, once a turn of the loop. *)
Example the_two_arms_inside_a_loop :
  release_frame_t [] 64 [ 2; 96; 0; 0; 96; 1; 127; 0 ] [ 0 ] [ 2; 0; 1 ] 99 [1]
    [ 3; 64; 32; 1; 4; 64; 32; 0; 16; 1; 5; 32; 0; 16; 1; 11; 12; 0; 11; 11 ] [ Some 0 ]
    [ RNamed 0%nat (RLocal 0) 6%nat; RNamed 0%nat (RLocal 0) 11%nat ] = true.
Proof. vm_compute. reflexivity. Qed.
