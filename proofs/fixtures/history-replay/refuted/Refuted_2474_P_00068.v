(* A statement of the module the compiler emits with this defect put back, as the path
   rule's proposer wrote it, shown FALSE: a block of one byte at 16, start 0, end 1, destination -1. The fit test adds the destination to the run's length and the sum wraps to 0, so the copy writes the byte before the payload.
   The memory is given as bytes: the word 1 at every aligned address below 256, zero beyond. *)
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardPathDiff GuardPathRefute GuardPathFalse.
From Stdlib Require Import ZArith List Lia.
Import ListNotations.
Open Scope Z_scope.

Example c : path_false 7
  [32; 8; 33; 3; 32; 8; 33; 11; 32; 0; 33; 35; 32; 1; 33; 36; 32; 2; 33; 37; 32; 36; 32; 11; 40; 2; 4; 173; 32; 36; 32; 11; 40; 2; 4; 173; 84; 27; 33; 36; 32; 35; 32; 36; 84; 32; 37; 32; 36; 124; 32; 35; 125; 32; 11; 40; 2; 4; 173; 88; 113; 4; 64; 32; 11; 65; 12; 106; 32; 37; 167; 106; 32; 11; 65; 12; 106; 32; 35; 167; 106; 32; 36; 32; 35; 125; 167; 252; 10; 0; 0]
  []
  true (WLen 3 0).
Proof. false_at (fun x : Z => if x =? 8 then 16 else if x =? 1 then 1 else if x =? 2 then 18446744073709551615 else 0) (tile 64 [1; 0; 0; 0]) 1000. Qed.
