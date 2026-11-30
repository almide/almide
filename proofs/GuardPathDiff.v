(* Almide trust spine — the kernel's READING, computed on one state.

   GuardPath.v's theorems are about a run of `pin`s over terms and what the
   terms come to (`pden`, `usem`, `bsem`). That bytes of a function mean that
   run is the trusted reading: no theorem here is about WebAssembly. This
   file makes the reading something an engine can be asked about.

   `diff_addr bs locs img` reads the window `bs` exactly as a statement does
   (`pdec`, then `prun`, then `frange` for the access the window ends in) and
   computes the address the access uses (`rlo`) in ONE state: the locals
   `locs` on entry (zero where not listed, as a function's own locals start),
   and a memory whose first bytes are `img` and whose every other byte is
   zero. The memory is the same under every number: the windows this is asked
   of write nothing.

   `ldsem` is this file's own statement of what a load reads from such a
   memory (little-endian, the opcode's width, the opcode's extension). It is
   part of the test, not of the rule: an engine that disagrees with it shows
   up exactly like one that disagrees with the reading.

   scripts/probe-path-rule/diff_windows.py takes straight-line windows from
   shipped modules, has an engine run the same bytes in the same state and
   return the address, and writes `diff_addr ... = Some <that address>` for
   the kernel to compute. A window is one this applies to only when every
   instruction in it has a meaning of its own in `usem` / `bsem` / `pstep`;
   an instruction read as "unknown" (`UOther`, `BOther`) says nothing an
   engine could contradict. *)

From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath.
Import ListNotations.
Open Scope Z_scope.

Definition byte_at (img : list Z) (a : Z) : Z :=
  if (0 <=? a) && (a <? Z.of_nat (length img)) then nth (Z.to_nat a) img 0 else 0.

Fixpoint le_at (img : list Z) (n : nat) (a : Z) : Z :=
  match n with
  | O => 0
  | S m => byte_at img a + 256 * le_at img m (a + 1)
  end.

(* The `bits` low bits of `v`, read as a signed number, in a value of `m`. *)
Definition sx (bits v m : Z) : Z :=
  if v <? 2 ^ (bits - 1) then v else (v - 2 ^ bits) mod m.

Definition ldsem (img : list Z) (op a : Z) : Z :=
  if op =? 40 then le_at img 4 a
  else if op =? 41 then le_at img 8 a
  else if op =? 44 then sx 8 (le_at img 1 a) M32
  else if op =? 45 then le_at img 1 a
  else if op =? 46 then sx 16 (le_at img 2 a) M32
  else if op =? 47 then le_at img 2 a
  else if op =? 48 then sx 8 (le_at img 1 a) M64
  else if op =? 49 then le_at img 1 a
  else if op =? 50 then sx 16 (le_at img 2 a) M64
  else if op =? 51 then le_at img 2 a
  else if op =? 52 then sx 32 (le_at img 4 a) M64
  else if op =? 53 then le_at img 4 a
  else 0.

Fixpoint assoc (l : list (Z * Z)) (x : Z) : Z :=
  match l with
  | [] => 0
  | (y, v) :: r => if y =? x then v else assoc r x
  end.

Definition diff_addr (bs : list Z) (locs : list (Z * Z)) (img : list Z) : option Z :=
  match pdec 0 (S (length bs)) bs [] [] with
  | Some (ws, f) =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s =>
          match frange f (match f with FStore _ _ => true | _ => false end) (pstk s) with
          | Some rg =>
              Some (rlo (assoc locs) (fun _ _ => 0) (fun _ op a => ldsem img op a)
                        (fun _ => 0) (fun _ _ => 0) (fun _ => 0)
                        (fun _ _ => 0) (fun _ _ _ => 0) rg)
          | None => None
          end
      | None => None
      end
  | None => None
  end.

(* One file of the test: the windows with their states and the engine's
   answers, and what the reading computes for each. *)
Definition diff_all (img : list Z) (cases : list (list Z * list (Z * Z) * Z)) : list (option Z) :=
  map (fun c => diff_addr (fst (fst c)) (snd (fst c)) img) cases.

Definition engine_all (cases : list (list Z * list (Z * Z) * Z)) : list (option Z) :=
  map (fun c => Some (snd c)) cases.

(* The control. Each element of `wrong` is one WRONG reading of some code (an
   operator read as its neighbour, operands the other way round, an offset
   one too large) with the engine's answers for the code as it is: the test
   notices the wrong reading when some state comes out different. *)
Definition same1 (a b : option Z) : bool :=
  match a, b with
  | Some x, Some y => x =? y
  | None, None => true
  | _, _ => false
  end.

Fixpoint same (a b : list (option Z)) : bool :=
  match a, b with
  | [], [] => true
  | x :: r, y :: s => same1 x y && same r s
  | _, _ => false
  end.

Definition noticed (img : list Z) (wrong : list (list (list Z * list (Z * Z) * Z))) : list bool :=
  map (fun cs => negb (same (diff_all img cs) (engine_all cs))) wrong.

(* `local.get 0 ; i32.const 8 ; i32.add ; i32.load offset=4`, local 0 = 16:
   the access is at 16 + 8 + 4. *)
Example the_address_of_a_load :
  diff_addr [32; 0; 65; 8; 106; 40; 2; 4] [(0, 16)] [] = Some 28.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i32.load8_s ; local.get 1 ; i32.store`, local 0 = 2, the
   byte at 2 is 255: the store's address is the byte read as a signed number,
   as an address (4294967295), and the value stored is not part of it. *)
Example a_signed_byte_as_an_address :
  diff_addr [32; 0; 44; 0; 0; 32; 1; 54; 2; 0] [(0, 2); (1, 7)] [0; 0; 255] = Some 4294967295.
Proof. vm_compute. reflexivity. Qed.

(* `local.get 0 ; i64.load ; i32.wrap_i64 ; i32.const 3 ; i32.shl ; i32.load`,
   local 0 = 1: eight bytes from address 1, least first (5, 1, 0, 0, 7, ...),
   wrapped to 32 bits (the 7 is the fifth byte and is gone), times eight. *)
Example eight_bytes_least_first :
  diff_addr [32; 0; 41; 3; 0; 167; 65; 3; 116; 40; 2; 0] [(0, 1)] [9; 5; 1; 0; 0; 7; 0; 0; 0]
  = Some ((5 + 256 * 1) * 8).
Proof. vm_compute. reflexivity. Qed.

(* A window that is not straight-line code of the access's own function (a
   call of another function before the access) is not read at all. *)
Example a_call_is_not_read :
  diff_addr [32; 0; 16; 5; 40; 2; 0] [(0, 16)] [] = None.
Proof. vm_compute. reflexivity. Qed.
