(* A statement of the module the compiler emits with this defect put back, as the path
   rule's proposer wrote it, shown FALSE: a list of one element at 16 and a count of 2^63 - 1. The count times 8 wraps to -8, which is under the length, so 2^32 - 8 bytes are read from a payload of 8.
   The memory is given as bytes: the word 8 at every aligned address below 256, zero beyond. *)
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardPathDiff GuardPathRefute GuardPathFalse.
From Stdlib Require Import ZArith List Lia.
Import ListNotations.
Open Scope Z_scope.

Example c : path_false 7
  [32; 0; 33; 9; 66; 255; 255; 255; 255; 255; 255; 255; 255; 255; 0; 33; 33; 32; 33; 66; 0; 32; 33; 66; 0; 85; 27; 33; 33; 32; 9; 40; 2; 4; 32; 9; 40; 2; 4; 173; 32; 33; 66; 8; 126; 32; 33; 66; 8; 126; 32; 9; 40; 2; 4; 173; 85; 27; 167; 32; 33; 66; 0; 83; 27; 33; 10; 32; 10; 16; 7; 33; 11; 32; 11; 65; 12; 106; 32; 9; 65; 12; 106; 32; 10; 252; 10; 0; 0]
  []
  false (WLen 0 0).
Proof. false_at (fun x : Z => if x =? 0 then 16 else 0) (tile 64 [8; 0; 0; 0]) 1000. Qed.
