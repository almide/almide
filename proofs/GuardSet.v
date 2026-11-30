(* Almide trust spine — a set of a module's functions, closed under its calls.

   GuardCompose.v's `exec_keeps` is about any family of trees. Here the
   family is a set `S` of the functions of ONE module, each with the tree the
   kernel reads for it from the module's bytes (GuardFunction.v's
   `module_tree`):

     `set_judged`  every member has every writing instruction judged
                   (`function_judged`);
     `set_closed`  every member calls, directly, only the allocator or a
                   member, and none has `memory.grow`: so every call an
                   execution of a member makes is one `exec` accounts for;
     `set_keeps`   the closed statement, whose only terms are the module's
                   bytes, the allocator's number and the set: the module
                   has one 32-bit unshared memory, the allocator's number
                   names the proven allocator, the set is closed, and in
                   every execution of a member through its calls
                   (GuardCompose.v's `exec`, nested to any depth) the bytes
                   asked about -- at or above the heap's start, in none of
                   the blocks the execution's calls of the allocator
                   returned, left alone by the allocator -- are what they
                   were, in every state of the member's run and at its end.

   Which functions go into `S` is proposed outside; the kernel checks the
   two conditions of the set proposed. What is NOT here is what
   GuardCompose.v says it does not have: `exec` is its own account of a
   call, an execution in which a call does not return is not one, and the
   allocator's contract is a premise at each call of it. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCompose.
Import ListNotations.
Open Scope Z_scope.

Definition member (S : list Z) (g : Z) : bool := existsb (Z.eqb g) S.

(* The trees of the set's members, as the kernel reads them. *)
Definition set_trees (wasm : list Z) (S : list Z) (g : Z) : option (list node) :=
  if member S g then module_tree wasm g else None.

Definition set_judged (wasm : list Z) (alloc H0 : Z) (S : list Z) : Prop :=
  Forall (fun g => function_judged wasm g alloc H0) S.

(* Members `S'` all call only the allocator or a function of `All`. *)
Definition closed_in (wasm : list Z) (alloc : Z) (All S' : list Z) : Prop :=
  Forall (fun g => exists tree, module_tree wasm g = Some tree
                                /\ calls_only (alloc :: All) tree = true) S'.

Definition set_closed (wasm : list Z) (alloc : Z) (S : list Z) : Prop :=
  closed_in wasm alloc S S.

Definition set_keeps (wasm : list Z) (alloc : Z) (S : list Z) : Prop :=
  one_memory wasm = true
  /\ exists H0, module_heap wasm alloc H0
  /\ set_closed wasm alloc S
  /\ forall uo bo (P : Z -> Prop),
       (forall x, P x -> H0 <= x) ->
       (forall d g Or fuel s tr o,
          exec uo bo alloc (set_trees wasm S) P d g Or fuel s tr o ->
          (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
          /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x))
       (* and of a run that has come to a state, from what came before it
          only (GuardCompose.v's `exec_upto`): the calls it met before that
          state returned and are accounted for; nothing is asked of the
          rest *)
       /\ (forall d g Or fuel s x,
             exec_upto uo bo alloc (set_trees wasm S) P d g Or fuel s x ->
             forall z, P z -> cmem x z = cmem s z).

Theorem set_keeps_intro : forall wasm alloc H0 S,
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  set_closed wasm alloc S ->
  set_judged wasm alloc H0 S ->
  set_keeps wasm alloc S.
Proof.
  intros wasm alloc H0 S H1 Hh Hc HJ.
  split; [exact H1 |]. exists H0. split; [exact Hh |]. split; [exact Hc |].
  intros uo bo P Hlow.
  assert (Hall : forall g' tree, set_trees wasm S g' = Some tree ->
            exists J, covered tree J = true /\ Forall (judged alloc H0 tree) J).
  { intros g' tree Ht. unfold set_trees in Ht.
    destruct (member S g') eqn:Em; [| discriminate Ht].
    unfold member in Em. apply existsb_exists in Em. destruct Em as (x & Hx & Ex).
    apply Z.eqb_eq in Ex. subst x.
    unfold set_judged in HJ. rewrite Forall_forall in HJ.
    destruct (HJ g' Hx) as (tree' & J & Ht' & Hcov & Hj).
    rewrite Ht in Ht'. injection Ht' as <-. exists J. split; [exact Hcov | exact Hj]. }
  split.
  - intros d g Or fuel s tr o He.
    exact (exec_keeps uo bo alloc H0 (set_trees wasm S) P Hall Hlow d g Or fuel s tr o He).
  - intros d g Or fuel s x He.
    exact (exec_upto_keeps uo bo alloc H0 (set_trees wasm S) P Hall Hlow d g Or fuel s x He).
Qed.

Print Assumptions set_keeps_intro.
