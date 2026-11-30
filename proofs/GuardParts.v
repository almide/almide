(* Almide trust spine — the parts a set's theorem takes premises about.

   GuardComposeArgs.v's `set_keeps_a` is about a set of a module's functions
   closed under calls: every call a member has is of the allocator, of a
   member, or of a function in a list `T` -- and of a call of a function in
   `T` the statement takes, as of the allocator's, a premise: it leaves the
   bytes asked about as it found them. `T` may be anything; the statement is
   then only as strong as its premises are true. This file says which
   functions the probe puts in `T`, as two things the kernel computes of the
   module's own bytes:

     `is_import`   the function is one the module imports: the host's. It has
                   no body in the module (`import_no_tree`).

     `is_free`     the function's body, as the module ships it, decodes to
                   the tree StructuralRuntime.v proves about (`free_body`,
                   the free lists' table at 48, no index bound): the module's
                   free routine, the one function of the four proven parts
                   that compiled code calls and that writes memory it did
                   not allocate in this call.

     `set_keeps_parts`   the closed statement: a set with its certificates,
                   and a list of parts, each an import or the free routine.

   So: executed through all its calls, a member changes no byte at or above
   the heap's start but in a block one of the activations was handed by the
   allocator, among the twelve bytes at an address some activation was
   entered with in a local its certificates name, or one that a call of the
   allocator, of the free routine or of the host changed.

   What it does NOT say. What a call of a part changes is a PREMISE at each
   such call, exactly as the allocator's contract is: nothing here ties the
   reference run's account of a call (any memory may come back) to
   StructuralRuntime.v's theorems about the free routine's tree (its own
   semantics: the block's first payload word and a slot of the table at 48
   for a block of a small class, the large free list's tree for a larger
   one), nor to any specification of the host's functions (`fd_write`
   stores a count where it is told to). The bytes asked about must be ones
   those calls leave alone; which bytes those are is the reader's to
   establish. And `is_import` says only that the number is below the count
   of imported functions -- not which import it is. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCompose GuardCalls GuardSet GuardComposeArgs.
(* Named in full, as in GuardFunction.v. *)
From AlmideTrust Require StructuralRuntime StructuralDecode StructuralShipped.
Import ListNotations.
Open Scope Z_scope.

(* Function `x` is one of the functions the module imports. *)
Definition is_import (wasm : list Z) (x : Z) : bool :=
  match code_of (sections_of wasm) with
  | Some (nimp, _) => (0 <=? x) && (x <? Z.of_nat nimp)
  | None => false
  end.

(* An import has no body in the module, so no tree: it is no member of any
   set, and what a call of it does is not read from the module. *)
Lemma import_no_tree : forall wasm x, is_import wasm x = true -> module_tree wasm x = None.
Proof.
  intros wasm x H. unfold is_import in H. unfold module_tree.
  destruct (module_sections wasm); [| reflexivity].
  destruct (code_of (sections_of wasm)) as [[nimp es]|]; [| discriminate H].
  apply andb_true_iff in H. destruct H as [_ H]. apply Z.ltb_lt in H.
  unfold body_at. replace (x - Z.of_nat nimp <? 0) with true; [reflexivity |].
  symmetry. apply Z.ltb_lt. lia.
Qed.

(* Function `fr` of the module IS the proven free routine: its body, as the
   module ships it, decodes to the tree StructuralRuntime.v's theorems are
   about, with the free lists' table at 48 and no index left to bind. *)
Definition is_free (wasm : list Z) (fr : Z) : Prop :=
  exists bs,
    body_at (code_of (sections_of wasm)) fr = Some bs
    /\ StructuralShipped.sdecode_bytes StructuralDecode.free_naming bs
       = Some (StructuralRuntime.free_body 48, StructuralShipped.no_roles).

Definition is_part (wasm : list Z) (x : Z) : Prop :=
  is_import wasm x = true \/ is_free wasm x.

(* A set of the module's functions with their certificates, closed under
   calls up to the allocator and the parts in `T`. *)
Definition set_keeps_parts (wasm : list Z) (alloc : Z) (T : list Z) (S : list (Z * list wcert)) : Prop :=
  Forall (is_part wasm) T /\ set_keeps_a wasm alloc T S.

Theorem set_keeps_parts_intro : forall wasm alloc H0 T S,
  Forall (is_part wasm) T ->
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  set_closed_a wasm alloc T S ->
  set_judged_a wasm alloc H0 S ->
  set_keeps_parts wasm alloc T S.
Proof.
  intros wasm alloc H0 T S HT H1 Hh Hc HJ.
  split; [exact HT |]. exact (set_keeps_a_intro wasm alloc H0 T S H1 Hh Hc HJ).
Qed.

Print Assumptions set_keeps_parts_intro.
Print Assumptions import_no_tree.

(* The free routine as StructuralDecode.v lists its bytes is one such body:
   the decoder that answers `is_free` reads it to the proven tree. *)
Example free_bytes_decode :
  StructuralShipped.sdecode_bytes StructuralDecode.free_naming StructuralDecode.free_bytes
  = Some (StructuralRuntime.free_body 48, StructuralShipped.no_roles).
Proof. vm_compute. reflexivity. Qed.

(* A body that is not it -- the same bytes with the last store (the block
   into the table's slot: the seven bytes in front of the final `end`) left
   out -- is refused: `is_free` does not hold of a function because the
   probe said so. *)
Example free_without_its_last_store :
  StructuralShipped.sdecode_bytes StructuralDecode.free_naming
    (firstn (length StructuralDecode.free_bytes - 8) StructuralDecode.free_bytes ++ [11])
  <> Some (StructuralRuntime.free_body 48, StructuralShipped.no_roles).
Proof. vm_compute. discriminate. Qed.
