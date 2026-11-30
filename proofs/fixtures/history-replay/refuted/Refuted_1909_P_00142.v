(* A statement of the module the compiler emits with this defect put back, as the path
   rule's proposer wrote it, shown FALSE: offset 2^63 - 1, one row, two columns, four-byte elements, on a block of 8 bytes at 16. Offset plus size wraps negative and passes the signed test, and the load reads from the byte before the payload.
   The memory is given as bytes: the word 8 at every aligned address below 256, zero beyond. *)
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardPathDiff GuardPathRefute GuardPathFalse.
From Stdlib Require Import ZArith List Lia.
Import ListNotations.
Open Scope Z_scope.

Example c : path_false 7
  [32; 0; 33; 18; 66; 255; 255; 255; 255; 255; 255; 255; 255; 255; 0; 33; 42; 66; 1; 33; 43; 66; 2; 33; 44; 66; 0; 32; 43; 32; 43; 66; 0; 83; 27; 33; 43; 66; 0; 32; 44; 32; 44; 66; 0; 83; 27; 33; 44; 32; 43; 66; 128; 128; 128; 128; 1; 85; 4; 64; 65; 199; 7; 33; 14; 65; 238; 7; 32; 14; 16; 8; 16; 3; 65; 1; 16; 41; 65; 1; 16; 1; 0; 11; 32; 43; 66; 0; 85; 4; 127; 32; 44; 66; 128; 128; 128; 128; 1; 32; 43; 127; 85; 5; 65; 0; 11; 4; 64; 65; 199; 7; 33; 14; 65; 238; 7; 32; 14; 16; 8; 16; 3; 65; 1; 16; 41; 65; 1; 16; 1; 0; 11; 32; 42; 32; 43; 32; 44; 126; 66; 4; 126; 124; 32; 18; 40; 2; 4; 173; 87; 4; 127; 32; 43; 32; 44; 126; 66; 8; 126; 66; 8; 124; 66; 128; 128; 252; 255; 7; 85; 4; 64; 65; 145; 7; 16; 3; 65; 1; 16; 41; 65; 1; 16; 1; 0; 11; 32; 43; 32; 44; 126; 66; 8; 126; 66; 8; 124; 167; 16; 7; 33; 19; 32; 19; 32; 43; 167; 54; 2; 12; 32; 19; 66; 0; 32; 44; 32; 43; 80; 27; 167; 54; 2; 16; 32; 19; 65; 20; 106; 65; 0; 32; 43; 32; 44; 126; 66; 8; 126; 167; 252; 11; 0; 65; 0; 33; 20; 32; 43; 32; 44; 126; 167; 33; 21; 2; 64; 3; 64; 32; 20; 32; 21; 79; 13; 1; 32; 19; 32; 20; 65; 8; 108; 106; 32; 18; 32; 42; 167; 106; 32; 20; 65; 4; 108; 106; 40; 0; 12]
  [190; 187; 57; 2; 20; 32; 20; 65; 1; 106; 33; 20; 12; 0; 11]
  false (WLen 0 0).
Proof. false_at (fun x : Z => if x =? 0 then 16 else 0) (tile 64 [8; 0; 0; 0]) 1000. Qed.
