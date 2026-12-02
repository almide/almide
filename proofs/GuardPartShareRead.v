(* GuardPartShareRead.v -- WHICH OF THE ROUTINES THAT WRITE IN PLACE READ WHETHER
   WHAT THEY WRITE IS SHARED.

   A block's first word counts its owners, and a block under the floor global
   is no block of the heap. Code that writes a list or a keyed table in place
   is right only when no one else holds it. This file says, of the PROVED
   TREES of three routines (the trees the kernel compares a module's bodies
   with, instruction by instruction), what they read:

     the push (GuardPartPush8.v's `push8_tree`) and the put (GuardPartMSet.v's
     `mset_tree`)     no `global.get` at all -- so no comparison with the
                      floor -- and no load of the count word of their first
                      operand. They read whether there is room, and where
                      there is, they write in place.
     the routine that keeps room (GuardPartResv.v's `resv_tree`)
                      one `global.get` and one load of that count word.

   So if the push or the put is called on a list or a table someone else
   holds, the other holder sees the write: NOTHING IN THESE TWO BODIES STOPS
   IT. Whether the code that calls them asks first is a question about the
   callers, and no file here answers it.

   What is counted is syntactic: `count_reads` is the number of places where
   the instructions that are no control, in the order the tree lists them,
   have `local.get 0` and then an `i32.load` at offset 0. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardPartPush8 GuardPartMSet GuardPartResv.
Import ListNotations.
Open Scope Z_scope.

(* No `global.get` among a tree's instructions. *)
Definition no_gget (t : list node) : bool :=
  forallb (fun qi => match snd qi with QGGet _ => false | _ => true end) (plains t).

(* The places where `local.get 0` is followed by an `i32.load` at offset 0. *)
Fixpoint pairs0 (l : list plain) : nat :=
  match l with
  | QGet 0 :: ((QLoad 40 0 :: _) as r) => S (pairs0 r)
  | _ :: r => pairs0 r
  | [] => 0%nat
  end.

Definition count_reads (t : list node) : nat := pairs0 (map snd (plains t)).

Example push_reads_no_owner : forall al cp dc,
  no_gget (push8_tree al cp dc) = true /\ count_reads (push8_tree al cp dc) = 0%nat.
Proof. intros al cp dc. split; reflexivity. Qed.

Example put_reads_no_owner : forall al dc ins,
  no_gget (mset_tree al dc ins) = true /\ count_reads (mset_tree al dc ins) = 0%nat.
Proof. intros al dc ins. split; reflexivity. Qed.

Example room_reads_the_owner : forall al cp ex dc g,
  no_gget (resv_tree al cp ex dc g) = false /\ count_reads (resv_tree al cp ex dc g) = 1%nat.
Proof. intros al cp ex dc g. split; reflexivity. Qed.

Print Assumptions push_reads_no_owner.
Print Assumptions put_reads_no_owner.
Print Assumptions room_reads_the_owner.
