(* Almide trust spine — two bodies that are NOT the shipped bytes and that the
   comparison "up to the bytes the instructions start at" answers `true` for.

   GuardPartRepos.v's `same_upto` (here GuardPartBalDiff.v's `bal_is`, the
   same comparison of a body given apart from a module) compares the TREE the
   kernel reads from a body with the proved tree, the bytes its instructions
   start at aside. It was written for a call index of two bytes, which moves
   the later instructions. It accepts more than that, and the kernel
   computes two cases here so that nobody has to take it from a hand trace:

     long_index    the balancing routine's body with its first instruction,
                   `local.get 0`, written with the index in two bytes
                   (`20 80 00` for `20 00`): every later instruction starts
                   one byte later. Up to start bytes: `true`. With the start
                   bytes compared: `false`.
     tail_call     the same body with `call rb; return` (`10 rb 0f`) written
                   as `return_call rb` (`12 rb`): the reader reads a call and
                   a return one byte on, and the later instructions start one
                   byte earlier. Up to start bytes: `true`. With the start
                   bytes compared: `false`.

   Both run as the shipped body does -- in the reference run, which uses
   the start bytes only to label the trace (`run_repos`), and in an engine.
   So what a `true` says is "the same tree of instructions", not "the
   shipped bytes but for the width of a call index".

   `BODY` is the balancing routine's instructions as one module of the
   corpus ships them (292 bytes; its rotations are functions 32 and 33). *)

From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmRefDiff GuardPartPrint
  GuardPartBal GuardPartRepos GuardPartBalDiff.
Import ListNotations.
Open Scope Z_scope.

Definition BODY : list Z :=
  [32; 0; 32; 1; 65; 4; 116; 106; 40; 2; 40; 65; 4; 116; 32; 0; 106; 40; 2; 48; 33; 3; 32; 0; 32; 1; 65; 4;
   116; 106; 40; 2; 44; 65; 4; 116; 32; 0; 106; 40; 2; 48; 33; 4; 32; 0; 32; 1; 65; 4; 116; 106; 32; 3; 32;
   4; 32; 3; 32; 4; 75; 27; 65; 1; 106; 54; 2; 48; 32; 0; 32; 1; 65; 4; 116; 106; 40; 2; 40; 65; 4; 116; 32;
   0; 106; 40; 2; 48; 32; 0; 32; 1; 65; 4; 116; 106; 40; 2; 44; 65; 4; 116; 32; 0; 106; 40; 2; 48; 107; 33;
   5; 32; 5; 65; 1; 74; 4; 64; 32; 0; 32; 1; 65; 4; 116; 106; 40; 2; 40; 33; 2; 32; 0; 32; 2; 65; 4; 116;
   106; 40; 2; 40; 65; 4; 116; 32; 0; 106; 40; 2; 48; 32; 0; 32; 2; 65; 4; 116; 106; 40; 2; 44; 65; 4; 116;
   32; 0; 106; 40; 2; 48; 73; 4; 64; 32; 0; 32; 1; 65; 4; 116; 106; 32; 0; 32; 2; 16; 32; 54; 2; 40; 11; 32;
   0; 32; 1; 16; 33; 15; 11; 32; 5; 65; 127; 72; 4; 64; 32; 0; 32; 1; 65; 4; 116; 106; 40; 2; 44; 33; 2; 32;
   0; 32; 2; 65; 4; 116; 106; 40; 2; 44; 65; 4; 116; 32; 0; 106; 40; 2; 48; 32; 0; 32; 2; 65; 4; 116; 106;
   40; 2; 40; 65; 4; 116; 32; 0; 106; 40; 2; 48; 73; 4; 64; 32; 0; 32; 1; 65; 4; 116; 106; 32; 0; 32; 2; 16;
   33; 54; 2; 44; 11; 32; 0; 32; 1; 16; 32; 15; 11; 32; 1; 11].

(* The tree read from the body IS the proved tree, start bytes and all. *)
Definition exact_is (body : list Z) (ra rb : Z) : bool :=
  match bal_read body ra rb with
  | Some t => tree_eqb t (bal_tree ra rb)
  | None => false
  end.

(* `local.get 0` with its index in two bytes. *)
Definition BODY_LONG : list Z := [32; 128; 0] ++ skipn 2 BODY.

(* `call 33; return` as `return_call 33`. *)
Definition BODY_TAIL : list Z := firstn 196 BODY ++ [18; 33] ++ skipn 199 BODY.

Example shipped : firstn 2 BODY = [32; 0] /\ firstn 3 (skipn 196 BODY) = [16; 33; 15]
  /\ bal_is BODY 32 33 = true /\ exact_is BODY 32 33 = true.
Proof. vm_compute. repeat split. Qed.

Example long_index : bal_is BODY_LONG 32 33 = true /\ exact_is BODY_LONG 32 33 = false.
Proof. vm_compute. split; reflexivity. Qed.

Example tail_call : bal_is BODY_TAIL 32 33 = true /\ exact_is BODY_TAIL 32 33 = false.
Proof. vm_compute. split; reflexivity. Qed.

Print Assumptions long_index.
Print Assumptions tail_call.
