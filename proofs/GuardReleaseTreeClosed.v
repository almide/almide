(* Almide trust spine — the release rule and the acquire rule on the
   function's tree, said of a module's own bytes.

   GuardReleaseTreeNone.v's two answers (and GuardAcquireTree.v's, at the end
   of this file: `tree_refuses_acquires`, `tree_accepts_acquires`) are about
   a frame given as a body and the three sections its tree is read with. Closed: the tree is the one the
   kernel reads for function `f` out of the module's bytes (GuardFunction.v's
   `module_tree`), and the body the one of its code section.

     `tree_refuses`   the kernel reads a tree for function `f` of the module,
                      and no certificates make the tree's rule accept its
                      release calls against the record's events;
     `tree_accepts`   the tree's rule accepts them with these certificates:
                      in every run of that tree each call is handed what its
                      certificate says (GuardReleaseTreeNone.v's
                      `release_on_tree_sound` says the rest).

   What it does NOT say: what GuardReleaseTreeNone.v lists. The record's
   events are a tool's reading of the record. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardReleaseNone GuardAcquireNone GuardThrough
  GuardModule GuardFunction GuardApart GuardReleaseTree GuardOwnTree GuardReleaseTreeNone GuardAcquireTree.
Import ListNotations.
Open Scope Z_scope.

Definition tree_refuses (wasm : list Z) (f : Z) (mvs : list (option (nat * nat))) (W : nat) (alloc : Z)
                        (rels : list Z) (evs : list (option Z)) : Prop :=
  exists tree body calls,
    module_tree wasm f = Some tree
    /\ body_at (code_of (sections_of wasm)) f = Some body
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ forall cs, release_on_tree mvs W alloc tree evs calls cs = false.

Theorem tree_refuses_intro : forall wasm types imps funcs f body mvs W alloc rels evs xs,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  release_tree_refused mvs W types imps funcs alloc rels body evs xs = true ->
  tree_refuses wasm f mvs W alloc rels evs.
Proof.
  intros wasm types imps funcs f body mvs W alloc rels evs xs Hm Hb H.
  destruct (release_tree_refused_sound mvs W types imps funcs alloc rels body evs xs H)
    as (tree & calls & Ht & Hinc & Hc & Hno).
  exists tree, body, calls.
  split; [exact (module_tree_intro wasm types imps funcs f body tree Hm Hb Ht Hinc) |].
  split; [exact (body_ok_sound _ _ _ Hb) |].
  split; [exact Hc | exact Hno].
Qed.

Definition tree_accepts (wasm : list Z) (f : Z) (mvs : list (option (nat * nat))) (W : nat) (alloc : Z)
                        (rels : list Z) (evs : list (option Z)) (cs : list rcert) : Prop :=
  exists tree body calls,
    module_tree wasm f = Some tree
    /\ body_at (code_of (sections_of wasm)) f = Some body
    /\ rel_calls (S (length body)) rels body O false [] = Some calls
    /\ release_on_tree mvs W alloc tree evs calls cs = true.

Theorem tree_accepts_intro : forall wasm types imps funcs f body mvs W alloc rels evs cs,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  release_tree_frame mvs W types imps funcs alloc rels body evs cs = true ->
  tree_accepts wasm f mvs W alloc rels evs cs.
Proof.
  intros wasm types imps funcs f body mvs W alloc rels evs cs Hm Hb H.
  unfold release_tree_frame in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [H Hok].
  apply andb_prop in H. destruct H as [Hr Hinc].
  destruct (rel_calls (S (length body)) rels body O false []) as [calls|] eqn:Ec; [| discriminate Hok].
  exists (tree_or_nil types imps funcs body), body, calls.
  split; [exact (module_tree_intro wasm types imps funcs f body _ Hm Hb
                   (tree_read_some types imps funcs body Hr) Hinc) |].
  split; [exact (body_ok_sound _ _ _ Hb) |].
  split; [exact Ec | exact Hok].
Qed.

Print Assumptions tree_refuses_intro.
Print Assumptions tree_accepts_intro.

(* ── the acquire rule on the tree (GuardAcquireTree.v), closed the same way ── *)

Definition tree_refuses_acquires (wasm : list Z) (f : Z) (W : nat) (alloc inc : Z)
                                 (E : list Z) (ps : list (nat * nat)) : Prop :=
  exists tree body calls,
    module_tree wasm f = Some tree
    /\ body_at (code_of (sections_of wasm)) f = Some body
    /\ inc_calls (S (length body)) inc body O = Some calls
    /\ forall cs, acquire_on_tree W alloc inc tree calls E cs ps = false.

Theorem tree_refuses_acquires_intro : forall wasm types imps funcs f body W alloc inc E ps xs,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  acquire_tree_refused W types imps funcs alloc inc body E ps xs = true ->
  tree_refuses_acquires wasm f W alloc inc E ps.
Proof.
  intros wasm types imps funcs f body W alloc inc E ps xs Hm Hb H.
  destruct (acquire_tree_refused_sound W types imps funcs alloc inc body E ps xs H)
    as (tree & calls & Ht & Hinc & Hc & Hno).
  exists tree, body, calls.
  split; [exact (module_tree_intro wasm types imps funcs f body tree Hm Hb Ht Hinc) |].
  split; [exact (body_ok_sound _ _ _ Hb) |].
  split; [exact Hc | exact Hno].
Qed.

Definition tree_accepts_acquires (wasm : list Z) (f : Z) (W : nat) (alloc inc : Z)
                                 (E : list Z) (xs : list tcert) (ps : list (nat * nat)) : Prop :=
  exists tree body calls,
    module_tree wasm f = Some tree
    /\ body_at (code_of (sections_of wasm)) f = Some body
    /\ inc_calls (S (length body)) inc body O = Some calls
    /\ acquire_on_tree W alloc inc tree calls E xs ps = true.

Theorem tree_accepts_acquires_intro : forall wasm types imps funcs f body W alloc inc E xs ps,
  module_ok wasm types imps funcs = true ->
  body_ok (code_of (sections_of wasm)) f body = true ->
  acquire_tree_frame W types imps funcs alloc inc body E xs ps = true ->
  tree_accepts_acquires wasm f W alloc inc E xs ps.
Proof.
  intros wasm types imps funcs f body W alloc inc E xs ps Hm Hb H.
  unfold acquire_tree_frame in H. cbv zeta in H.
  apply andb_prop in H. destruct H as [H Hok].
  apply andb_prop in H. destruct H as [Hr Hinc].
  destruct (inc_calls (S (length body)) inc body O) as [calls|] eqn:Ec; [| discriminate Hok].
  exists (tree_or_nil types imps funcs body), body, calls.
  split; [exact (module_tree_intro wasm types imps funcs f body _ Hm Hb
                   (tree_read_some types imps funcs body Hr) Hinc) |].
  split; [exact (body_ok_sound _ _ _ Hb) |].
  split; [exact Ec | exact Hok].
Qed.

Print Assumptions tree_refuses_acquires_intro.
Print Assumptions tree_accepts_acquires_intro.
