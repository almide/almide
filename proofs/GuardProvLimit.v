(* A STATED LIMIT of proofs/GuardProv.v, as examples the kernel computes.

   The rule says where the address of a load or a store came from: a block
   an allocation of the same run handed back, with its size. It does not say
   that the block is STILL allocated when the access comes. Both functions
   below are listed, with the same sources they would have without the call
   in the middle:

   - a block handed to a routine that takes it and leaves nothing (a
     release), then read;
   - a block handed to a routine that hands back a block of its own or its
     operand (one that grows a block), then read through the OLD local.

   So the row of the yardstick this rule fills is a statement under a premise
   about the heap (the block is live), and no control of the rule's listing
   can show these two refused: nothing in the rule looks. *)
From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWasmRef GuardProv.
Import ListNotations.
Open Scope Z_scope.

(* The allocator is function 1. Function 9 takes one value and leaves none;
   function 7 hands back a block it allocated or its first operand. *)
Definition lim_sm : list entry := [(7, 1%nat, [SFresh; SParam 0]); (9, 1%nat, [])].

(* local 1 := alloc(16); f9(local 1); load at 12 (4 bytes) through local 1 *)
Definition lim_released : list node :=
  [NPlain 0 (QConst 16); NCall 2 1 1 1; NPlain 4 (QSet 1);
   NPlain 6 (QGet 1); NCall 8 9 1 0;
   NPlain 10 (QGet 1); NPlain 12 (QLoad 40 12)].

Example a_block_handed_to_a_release_is_still_listed :
  collect 1 3 0 lim_sm lim_released 1 = [(12, 0%nat, [SSized 16])].
Proof. vm_compute. reflexivity. Qed.

(* the same function without the call: the same list *)
Definition lim_kept : list node :=
  [NPlain 0 (QConst 16); NCall 2 1 1 1; NPlain 4 (QSet 1);
   NPlain 10 (QGet 1); NPlain 12 (QLoad 40 12)].

Example the_call_in_the_middle_changes_nothing :
  collect 1 3 0 lim_sm lim_kept 1 = collect 1 3 0 lim_sm lim_released 1.
Proof. vm_compute. reflexivity. Qed.

(* local 1 := alloc(16); local 2 := f7(local 1); load at 12 through local 1 *)
Definition lim_grown : list node :=
  [NPlain 0 (QConst 16); NCall 2 1 1 1; NPlain 4 (QSet 1);
   NPlain 6 (QGet 1); NCall 8 7 1 1; NPlain 10 (QSet 2);
   NPlain 12 (QGet 1); NPlain 14 (QLoad 40 12)].

Example an_old_address_after_a_growth_is_still_listed :
  collect 1 3 0 lim_sm lim_grown 1 = [(14, 0%nat, [SSized 16])].
Proof. vm_compute. reflexivity. Qed.
