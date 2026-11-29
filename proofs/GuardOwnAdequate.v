(* Almide trust spine — what a release call is handed, in every run of the
   function, said of a module's own bytes.

   GuardOwnTree.v makes the release rule's check of one call on the path the
   function's TREE gives (`rtree_ok`, `mtree_ok`) and says what it means in
   every run of that tree (`release_adequate`, `moved_adequate`): each time
   the run comes to the call with an operand on its stack, the operand is the
   holder's value in the state the run is in (for a moved credit: what the
   local held in a state the run was in at the first byte of the stretch).
   Those are about a tree, whatever it is a tree of.

   Here they are closed: the tree is the one the kernel reads for function
   `f` out of the module's bytes (GuardFunction.v's `module_tree`: the
   sections, the function's entry of the code section, its instructions,
   each starting at a byte of its own).

     `call_handed`, `call_handed_intro`
     `call_moved`,  `call_moved_intro`

   What it does NOT say: what GuardOwnTree.v lists. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardRelease GuardThrough GuardModule GuardFunction.
From AlmideTrust Require Export GuardOwnTree.
Import ListNotations.
Open Scope Z_scope.

Lemma module_tree_apart : forall wasm f tree,
  module_tree wasm f = Some tree -> incb (poss tree) = true.
Proof.
  intros wasm f tree H. unfold module_tree in H. cbv zeta in H.
  destruct (module_sections wasm); [| discriminate H].
  destruct (body_at (code_of (sections_of wasm)) f); [| discriminate H].
  destruct (tree_of _ _ _ _) as [t|]; [| discriminate H].
  destruct (incb (poss t)) eqn:E; [| discriminate H].
  injection H as <-. exact E.
Qed.

(* In every run of function `f` of the module, each time the run comes to
   the call at byte `p` with an operand on its stack, the operand is the
   holder's value in the state the run is in. *)
Definition call_handed (wasm : list Z) (f : Z) (p : nat) (h : rholder) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ forall uo bo Or fuel s tr o,
         run uo bo Or fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (1 <= length (cstk x))%nat ->
         exists v rest, cstk x = v :: rest /\ handed_in h x v.

Theorem call_handed_intro : forall wasm f alloc r a p h tree,
  module_tree wasm f = Some tree ->
  rtree_ok alloc r a p tree h = true ->
  call_handed wasm f p h.
Proof.
  intros wasm f alloc r a p h tree Ht H. exists tree. split; [exact Ht |].
  intros uo bo Or fuel s tr o Hr x Hx Hlen.
  exact (release_adequate alloc r a p tree h (module_tree_apart wasm f tree Ht) H uo bo Or fuel s tr o Hr x Hx Hlen).
Qed.

Print Assumptions call_handed_intro.

(* A moved credit, closed: about function `f` of the module's own bytes. *)
Definition call_moved (wasm : list Z) (f : Z) (a p : nat) (n : Z) : Prop :=
  exists tree,
    module_tree wasm f = Some tree
    /\ forall uo bo Or fuel s tr o,
         run uo bo Or fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (1 <= length (cstk x))%nat ->
         exists v rest sa,
           cstk x = v :: rest /\ In (a, sa) tr /\ (cev sa <= cev x)%nat /\ v = cloc sa n.

Theorem call_moved_intro : forall wasm f alloc r a p n tree,
  module_tree wasm f = Some tree ->
  mtree_ok alloc r a p tree n = true ->
  call_moved wasm f a p n.
Proof.
  intros wasm f alloc r a p n tree Ht H. exists tree. split; [exact Ht |].
  intros uo bo Or fuel s tr o Hr x Hx Hlen.
  exact (moved_adequate alloc r a p tree n (module_tree_apart wasm f tree Ht) H uo bo Or fuel s tr o Hr x Hx Hlen).
Qed.

Print Assumptions call_moved_intro.
