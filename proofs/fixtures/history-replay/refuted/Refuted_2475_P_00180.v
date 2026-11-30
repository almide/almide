(* A statement of the module the compiler emits with this defect put back, as the path
   rule's proposer wrote it, shown FALSE: the call site with start -3 and end -1, on a block at 16 whose every aligned word, in the first 256 bytes of memory, reads 2 (two words a row). With no floor under the start the copy reads its 48 bytes from 48 bytes before the rows.
   The memory is given as bytes: the word 2 at every aligned address below 256, zero beyond. *)
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardPathDiff GuardPathRefute GuardPathFalse.
From Stdlib Require Import ZArith List Lia.
Import ListNotations.
Open Scope Z_scope.

Example c : path_false 7
  [32; 0; 33; 20; 32; 20; 40; 2; 12; 33; 21; 32; 20; 40; 2; 16; 33; 22; 66; 125; 33; 44; 66; 127; 33; 45; 32; 45; 66; 0; 32; 45; 66; 0; 85; 27; 33; 45; 32; 45; 66; 0; 83; 32; 45; 32; 21; 173; 85; 114; 4; 126; 32; 21; 173; 5; 32; 45; 11; 33; 45; 32; 44; 32; 45; 83; 4; 127; 32; 45; 32; 44; 125; 167; 5; 65; 0; 11; 33; 23; 32; 22; 33; 24; 32; 24; 65; 0; 32; 23; 27; 33; 24; 32; 23; 32; 24; 108; 65; 8; 108; 65; 8; 106; 16; 7; 33; 25; 32; 25; 32; 23; 54; 2; 12; 32; 25; 65; 0; 32; 24; 32; 23; 69; 27; 54; 2; 16; 32; 23; 4; 64; 32; 44; 167; 33; 26; 32; 25; 65; 20; 106; 32; 20; 65; 20; 106; 32; 26; 32; 22; 108; 65; 3; 116; 106; 32; 23; 32; 22; 108; 65; 3; 116; 252; 10; 0; 0]
  []
  false (WLen 0 0).
Proof. false_at (fun x : Z => if x =? 0 then 16 else 0) (tile 64 [2; 0; 0; 0]) 1000. Qed.
