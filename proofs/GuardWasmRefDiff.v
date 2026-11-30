(* Almide trust spine — the reference run, computed on one state.

   GuardWasmRef.v's `run` is this development's own statement of how a
   function body runs: blocks on a stack of their own, `br` by depth, a loop
   that starts again, `br_table`, `if` and `else`, stores that write bytes,
   and a call that leaves what an oracle says. GuardPathAdequate.v's theorem
   is about that run. Nothing ties `run` to a WebAssembly engine but reading
   it. This file makes it something an engine can contradict.

   `ref_end fuel body sigs locs img` reads `body` (the instruction bytes of
   a whole function, its closing `end` included) as a tree and runs it from
   ONE state: the locals `locs` (zero where not listed, as a function's own
   locals start), an empty stack, every global zero, and a memory whose
   first bytes are `img` and whose every other byte is zero. The oracle is
   `stub`: call number `k` leaves values, globals and a memory that are
   fixed functions of `k`.

   scripts/probe-path-rule/diff_ref.py takes whole function bodies from
   shipped modules, puts each in a module where every function it calls is
   a stand-in that does what `stub` says, has an engine run the same bytes
   from the same state, and writes `ref_sum ... = Some <what the engine
   returned>` for the kernel to compute. What is compared is one number
   folded from everything the run leaves that the body can reach: the
   values the function returns, every global, the number of calls made,
   every call in order with the function called and the operands given it,
   and every byte of memory (`CK`: the one page).

   Where the engine traps (an address beyond memory, a division by zero)
   there is nothing to compare: `run` goes on where the specification
   traps, so a statement about every run of `run` is about every run of the
   engine and more. Those states are counted apart.

   A float is its bits here, as in GuardWasmRef.v: a float constant, a float
   load, a float store and a reinterpretation move them unchanged. An
   integer instruction outside GuardPath.v's table has the engine's meaning
   here (`uo_real`, `bo_real`: `run` takes it as some function of its
   operands). A body with a float instruction that computes is not asked:
   this file gives those no meaning. *)

From Stdlib Require Import ZArith List Bool FMapPositive.
From Stdlib Require Uint63.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef.
Import ListNotations.
Open Scope Z_scope.

(* ── the first state ── *)

(* The image, looked up in a number of steps that does not grow with the
   address. *)
Definition image : Type := PositiveMap.t Z.

Definition image_of (img : list Z) : image :=
  snd (fold_left (fun (im : positive * image) (b : Z) =>
                    (Pos.succ (fst im), PositiveMap.add (fst im) b (snd im)))
                 img (1%positive, PositiveMap.empty Z)).

Definition rbyte (im : image) (a : Z) : Z :=
  if 0 <=? a then
    match PositiveMap.find (Z.to_pos (a + 1)) im with
    | Some b => b
    | None => 0
    end
  else 0.

Fixpoint rlook (locs : list (Z * Z)) (x : Z) : Z :=
  match locs with
  | [] => 0
  | (y, v) :: r => if y =? x then v else rlook r x
  end.

(* ── what a call leaves ── *)

(* Call number `k` leaves, `j` values from the top of the stack, a small
   number; in global `g`, a small number; and a memory of one page whose
   every 32-bit word is a small number. Small, so that a body that takes
   one of them as an address goes on in memory, and one that counts up to
   it ends within the fuel. The stand-ins diff_ref.py writes compute the
   same three. *)
Definition stub_val (k j : nat) : Z := (Z.of_nat k * 11 + Z.of_nat j * 29 + 3) mod 64.

Definition stub_glo (k : nat) (g : Z) : Z := (Z.of_nat k * 5 + g * 3 + 1) mod 1024.

Definition stub_word (k : nat) (w : Z) : Z := Z.land (13 * w + 7 * Z.of_nat k) 63.

(* Byte `a` of memory: byte `a mod 4` of word `a / 4`, least first. Written
   with shifts and masks: this is computed for every byte compared. *)
Definition stub_mem (k : nat) (a : Z) : Z :=
  if (0 <=? a) && (a <? 65536)
  then Z.land (Z.shiftr (stub_word k (Z.shiftr a 2)) (8 * Z.land a 3)) 255
  else 0.

Definition stub : orc := mkO stub_mem stub_glo stub_val.

(* ── where a state starts ── *)

(* A state gives, beside its locals, two numbers under the names -1 and -2
   (no local has such a name; a name not given reads 0):

     -1  the number of the first call. From `z` the calls are numbers
         `z`, `z + 1`, ..., so what the stand-ins leave differs with it;
     -2  the memory. 0: the image. `m + 1`: every word the small number the
         stand-in of call `m` writes (`stub_mem m`).

   So two states of one body differ in what its calls return and in what it
   reads from memory before any call, not only in its arguments. diff_ref.py
   writes the same into the function that runs the state. *)
Definition first_mem (im : image) (m : Z) : Z -> Z :=
  if m =? 0 then rbyte im else stub_mem (Z.to_nat (m - 1)).

Definition first_state (locs : list (Z * Z)) (im : image) : cst :=
  mkC (rlook locs) [] (first_mem im (rlook locs (-2))) (fun _ => 0) (Z.to_nat (rlook locs (-1))).

(* What each function a body calls takes and leaves: (index, operands,
   results). *)
Fixpoint sig_of (sigs : list (Z * Z * Z)) (x : Z) : option (nat * nat) :=
  match sigs with
  | [] => None
  | (y, np, nr) :: r => if y =? x then Some (Z.to_nat np, Z.to_nat nr) else sig_of r x
  end.

(* ── the integer instructions outside GuardPath.v's table ── *)

(* `run` takes an instruction outside the table as SOME function of its
   operands (`uo`, `bo`), and the theorem is about every such function. The
   engine's is one of them, written here for the integer instructions: the
   test is then of `run` with the functions the engine has. Where the engine
   traps (a remainder by zero) the value here is never compared. *)
Definition sx (bits v : Z) : Z :=
  let x := v mod 2 ^ bits in if x <? 2 ^ (bits - 1) then x else x - 2 ^ bits.

Definition clz (w v : Z) : Z := if v =? 0 then w else w - 1 - Z.log2 v.

Definition ctz (w v : Z) : Z := if v =? 0 then w else Z.log2 (Z.land v (- v)).

Fixpoint popn (n : nat) (v : Z) : Z :=
  match n with
  | O => 0
  | S k => (if Z.odd v then 1 else 0) + popn k (Z.div2 v)
  end.

Definition rotl (w a k : Z) : Z := (a * 2 ^ k) mod 2 ^ w + a / 2 ^ (w - k).

Definition rotr (w a k : Z) : Z := a / 2 ^ k + (a * 2 ^ (w - k)) mod 2 ^ w.

Definition uo_real (op v : Z) : Z :=
  if op =? 103 then clz 32 (u32 v)
  else if op =? 104 then ctz 32 (u32 v)
  else if op =? 105 then popn 32 (u32 v)
  else if op =? 121 then clz 64 (u64 v)
  else if op =? 122 then ctz 64 (u64 v)
  else if op =? 123 then popn 64 (u64 v)
  else if (188 <=? op) && (op <=? 191) then v          (* a reinterpretation: the same bits *)
  else if op =? 192 then sx 8 v mod M32
  else if op =? 193 then sx 16 v mod M32
  else if op =? 194 then sx 8 v mod M64
  else if op =? 195 then sx 16 v mod M64
  else if op =? 196 then sx 32 v mod M64
  else 0.

Definition bo_real (op a b : Z) : Z :=
  if op =? 109 then Z.quot (s32 a) (s32 b) mod M32
  else if op =? 111 then Z.rem (s32 a) (s32 b) mod M32
  else if op =? 112 then (if u32 b =? 0 then 0 else u32 a mod u32 b)
  else if op =? 115 then Z.lxor (u32 a) (u32 b)
  else if op =? 117 then Z.shiftr (s32 a) (u32 b mod 32) mod M32
  else if op =? 119 then rotl 32 (u32 a) (u32 b mod 32)
  else if op =? 120 then rotr 32 (u32 a) (u32 b mod 32)
  else if op =? 129 then Z.rem (s64 a) (s64 b) mod M64
  else if op =? 130 then (if u64 b =? 0 then 0 else u64 a mod u64 b)
  else if op =? 131 then Z.land (u64 a) (u64 b)
  else if op =? 132 then Z.lor (u64 a) (u64 b)
  else if op =? 133 then Z.lxor (u64 a) (u64 b)
  else if op =? 134 then (u64 a * 2 ^ (u64 b mod 64)) mod M64
  else if op =? 135 then Z.shiftr (s64 a) (u64 b mod 64) mod M64
  else if op =? 136 then u64 a / 2 ^ (u64 b mod 64)
  else if op =? 137 then rotl 64 (u64 a) (u64 b mod 64)
  else if op =? 138 then rotr 64 (u64 a) (u64 b mod 64)
  else 0.

(* ── the run ── *)

(* How a run ended: in a state (at the body's end, at a `return`, or at a
   branch out of the outermost block), in a trap (`unreachable`, or an
   instruction with too few operands), out of fuel, or the body is not read
   as a tree. *)
Inductive rend : Type :=
  | REnd (tree : list node) (tr : trace) (s : cst)
  | RTrap
  | RFuel
  | RUnread.

Definition ref_end (fuel : nat) (body : list Z) (sigs : list (Z * Z * Z)) (locs : list (Z * Z))
                   (im : image) : rend :=
  match parse_body (sig_of sigs) (fun _ => None) body with
  | Some tree =>
      match run uo_real bo_real stub fuel tree (first_state locs im) with
      | (tr, ONext s) => REnd tree tr s
      | (tr, ORet s) => REnd tree tr s
      | (tr, OBr _ s) => REnd tree tr s
      | (_, OTrap) => RTrap
      | (_, OFuel) => RFuel
      end
  | None => RUnread
  end.

(* The value on top where the run ends: for the examples below. *)
Definition ref_top (fuel : nat) (body : list Z) (sigs : list (Z * Z * Z)) (locs : list (Z * Z))
                   (img : list Z) : option Z :=
  match ref_end fuel body sigs locs (image_of img) with
  | REnd _ _ s => hd_error (cstk s)
  | _ => None
  end.

(* ── everything the run leaves, as one number ── *)

(* `65537 * h + v` in 64 bits. An odd multiplier: no value folded in is ever
   lost to a later one. A mask, not `mod`: this runs once for every byte
   compared. *)
Definition fold1 (h v : Z) : Z := Z.land (65537 * h + v) 18446744073709551615.

Fixpoint sum_glo (n : nat) (g : Z -> Z) (x h : Z) : Z :=
  match n with
  | O => h
  | S k => sum_glo k g (x + 1) (fold1 h (g x))
  end.

(* Memory is folded apart, in the machine's own 63-bit numbers: `65537 * h +
   v` in 63 bits (what the engine's 64-bit fold is after a mask of 63 bits).
   The whole page is 65,536 of these a state; in `Z` that was eight times
   what the first 8,192 bytes had cost, and most of a run's time. *)
Definition foldm (h : Uint63.int) (v : Z) : Uint63.int :=
  Uint63.add (Uint63.mul (Uint63.of_Z 65537) h) (Uint63.of_Z v).

Fixpoint sum_mem (n : nat) (m : Z -> Z) (a : Z) (h : Uint63.int) : Uint63.int :=
  match n with
  | O => h
  | S k => sum_mem k m (a + 1) (foldm h (mbyte m a))
  end.

(* The bytes of memory compared: the whole page. *)
Definition CK : Z := 65536.

(* The calls of a tree: where each is, the function it calls and how many
   operands that takes. *)
Fixpoint calls_in (fuel : nat) (ns : list node) : list (nat * (Z * nat)) :=
  match fuel with
  | O => []
  | S f =>
      flat_map (fun n : node =>
                  match n with
                  | NCall pos x np _ => [(pos, (x, np))]
                  | NBlock _ _ body => calls_in f body
                  | NLoop _ _ body => calls_in f body
                  | NIf _ _ _ thn els => calls_in f thn ++ calls_in f els
                  | _ => []
                  end) ns
  end.

Definition call_map (tree : list node) : PositiveMap.t (Z * nat) :=
  fold_left (fun (m : PositiveMap.t (Z * nat)) (c : nat * (Z * nat)) =>
               PositiveMap.add (Pos.of_succ_nat (fst c)) (snd c) m)
            (calls_in (S (length (poss tree))) tree) (PositiveMap.empty (Z * nat)).

(* Every call the run made, in order, as one number: the function called
   and the operands it was given, from the top of the stack. Read off the
   trace `run` keeps (an event at a call's byte is that call, in the state
   it was made in). A stand-in folds the same from its own index and its
   own arguments, so what a body PASSES to a call is compared although the
   call then writes all of memory. *)
Definition call_log (tree : list node) (tr : trace) : Z :=
  let cm := call_map tree in
  if PositiveMap.is_empty cm then 0
  else fold_left (fun (h : Z) (e : nat * cst) =>
                    match PositiveMap.find (Pos.of_succ_nat (fst e)) cm with
                    | Some (x, np) => fold_left fold1 (firstn np (cstk (snd e))) (fold1 h x)
                    | None => h
                    end) tr 0.

(* The `nres` values the function returns, from the top; globals `0` to
   `ng - 1`; the number of calls made; the calls; memory's first `CK`
   bytes. *)
Definition sum_of (nres ng : Z) (tree : list node) (tr : trace) (s : cst) : option Z :=
  if (Z.to_nat nres <=? length (cstk s))%nat then
    let h1 := fold_left fold1 (firstn (Z.to_nat nres) (cstk s)) 0 in
    let h2 := sum_glo (Z.to_nat ng) (cglo s) 0 h1 in
    let h3 := fold1 (fold1 h2 (Z.of_nat (cev s))) (call_log tree tr) in
    Some (fold1 h3 (Uint63.to_Z (sum_mem (Z.to_nat CK) (cmem s) 0 (Uint63.of_Z 0))))
  else None.

(* One state of one test: the body, what its callees take and leave, the
   numbers of results and of globals, the locals, and the engine's number. *)
Definition tcase : Type := (list Z * list (Z * Z * Z) * (Z * Z) * list (Z * Z) * Z)%type.

Definition ref_sum (fuel : nat) (im : image) (c : tcase) : option Z :=
  let '(body, sigs, (nres, ng), locs, _) := c in
  match ref_end fuel body sigs locs im with
  | REnd tree tr s => sum_of nres ng tree tr s
  | _ => None
  end.

(* 0: a number; 1: fewer values than the function returns; 2: a trap;
   3: out of fuel; 4: not read. *)
Definition ref_why (fuel : nat) (im : image) (c : tcase) : Z :=
  let '(body, sigs, (nres, ng), locs, _) := c in
  match ref_end fuel body sigs locs im with
  | REnd tree tr s => match sum_of nres ng tree tr s with Some _ => 0 | None => 1 end
  | RTrap => 2
  | RFuel => 3
  | RUnread => 4
  end.

(* One file of the test: what the run computes for each state, and what the
   engine returned. *)
Definition ref_all (fuel : nat) (img : list Z) (cases : list tcase) : list (option Z) :=
  let im := image_of img in map (ref_sum fuel im) cases.

Definition ref_whys (fuel : nat) (img : list Z) (cases : list tcase) : list Z :=
  let im := image_of img in map (ref_why fuel im) cases.

Definition engine_all (cases : list tcase) : list (option Z) :=
  map (fun c : tcase => Some (snd c)) cases.

(* ── the control ── *)

(* Each element of `wrong` is one WRONG body (the condition of a `br_if` or
   of an `if` turned round, a loop read as a block) with the states of the
   body AS IT IS and the engine's numbers for them.
   A wrong body often does not end, so the control has a fuel of its own,
   smaller, and compares only the states in which the body as it is leaves
   the engine's number within that fuel. 1: in some such state the wrong
   body leaves a number that is not the engine's. 2: in none, but in some
   it leaves none (it traps, or does not end in this fuel). 0: in every
   such state it leaves the engine's number, and the wrong body is not
   noticed. 3: there is no such state, and nothing is compared. *)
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

Definition other1 (a b : option Z) : bool :=
  match a, b with
  | Some x, Some y => negb (x =? y)
  | _, _ => false
  end.

Fixpoint other (a b : list (option Z)) : bool :=
  match a, b with
  | x :: r, y :: s => other1 x y || other r s
  | _, _ => false
  end.

Definition how (a b : list (option Z)) : Z :=
  if other a b then 1 else if same a b then 0 else 2.

Definition with_body (b : list Z) (c : tcase) : tcase :=
  let '(_, sigs, nn, locs, want) := c in (b, sigs, nn, locs, want).

(* How often a run of the body as it is comes to the instruction at byte
   `p`: read off the trace `run` keeps. *)
Fixpoint count_pos (p : nat) (t : trace) : nat :=
  match t with
  | [] => O
  | e :: r => ((if Nat.eqb (fst e) p then 1 else 0) + count_pos p r)%nat
  end.

Definition ref_comes (fuel : nat) (im : image) (p need : nat) (c : tcase) : bool :=
  let '(body, sigs, _, locs, _) := c in
  match parse_body (sig_of sigs) (fun _ => None) body with
  | Some tree =>
      let tr := fst (run uo_real bo_real stub fuel tree (first_state locs im)) in
      Nat.leb need (count_pos p tr)
  | None => false
  end.

(* An element: the wrong body, the byte of the instruction made wrong and
   how often a run must come to it for the change to show (once for a
   condition; twice for a loop, which shows only when it starts again), and
   the states. A wrong body not noticed is 0 when some compared state comes
   to that instruction that often, and 4 when none does: then the states do
   not try it. *)
Definition noticed_how (fuel : nat) (img : list Z)
                       (wrong : list (list Z * (Z * Z) * list tcase)) : list Z :=
  let im := image_of img in
  map (fun w : list Z * (Z * Z) * list tcase =>
         let '(wb, (p, need), states) := w in
         match filter (fun c : tcase => same1 (ref_sum fuel im c) (Some (snd c))) states with
         | [] => 3
         | ended =>
             let cs := map (with_body wb) ended in
             let h := how (map (ref_sum fuel im) cs) (engine_all cs) in
             if (h =? 0) && negb (existsb (ref_comes fuel im (Z.to_nat p) (Z.to_nat need)) ended)
             then 4 else h
         end) wrong.

(* ── examples ── *)

(* `block (result i32) ; local.get 0 ; local.get 0 ; br_if 0 ; drop ;
   i32.const 7 ; end`: with local 0 = 5 the branch is taken and the block's
   value is 5; with local 0 = 0 it is not, and the value is 7. *)
Example a_branch_carries_the_blocks_value :
  ref_top 50 [ 2; 127; 32; 0; 32; 0; 13; 0; 26; 65; 7; 11; 11 ] [] [(0, 5)] [] = Some 5
  /\ ref_top 50 [ 2; 127; 32; 0; 32; 0; 13; 0; 26; 65; 7; 11; 11 ] [] [(0, 0)] [] = Some 7.
Proof. vm_compute. split; reflexivity. Qed.

(* `loop ; local.get 1 ; local.get 0 ; i32.add ; local.set 1 ; local.get 0 ;
   i32.const 1 ; i32.sub ; local.tee 0 ; br_if 0 ; end ; local.get 1`: the
   sum 4 + 3 + 2 + 1. *)
Definition ex_loop : list Z :=
  [ 3; 64; 32; 1; 32; 0; 106; 33; 1; 32; 0; 65; 1; 107; 34; 0; 13; 0; 11; 32; 1; 11 ].

Example a_loop_runs_its_body_again : ref_top 200 ex_loop [] [(0, 4)] [] = Some 10.
Proof. vm_compute. reflexivity. Qed.

(* `block ; block ; local.get 0 ; br_table 0 1 0 ; end ; i32.const 11 ; return ;
   end ; i32.const 22`: a body with a `br_table` is NOT read into a tree
   (no body of the measured corpus holds one, so the run of one was never
   set against an engine): there is no run of it here to compare. *)
Definition ex_table : list Z :=
  [ 2; 64; 2; 64; 32; 0; 14; 2; 0; 1; 0; 11; 65; 11; 15; 11; 65; 22; 11 ].

Example a_table_of_branches_is_not_read :
  ref_top 50 ex_table [] [(0, 0)] [] = None
  /\ ref_top 50 ex_table [] [(0, 1)] [] = None.
Proof. vm_compute. split; reflexivity. Qed.

(* `i32.const 8 ; i32.const 513 ; i32.store ; i32.const 9 ; i32.load8_u`: the
   store writes 1, 2, 0, 0 from address 8; the byte at 9 is 2. *)
Example a_store_writes_bytes_least_first :
  ref_top 50 [ 65; 8; 65; 129; 4; 54; 2; 0; 65; 9; 45; 0; 0; 11 ] [] [] [] = Some 2.
Proof. vm_compute. reflexivity. Qed.

(* `i32.const 0 ; f64.load ; local.set 0 ; i32.const 16 ; local.get 0 ;
   f64.store ; i32.const 17 ; i32.load8_u`: a float loaded and stored again
   carries its bytes; the byte at 17 is the image's byte at 1. *)
Example a_float_carries_its_bytes :
  ref_top 50 [ 65; 0; 43; 3; 0; 33; 0; 65; 16; 32; 0; 57; 3; 0; 65; 17; 45; 0; 0; 11 ] [] []
          [ 10; 20; 30; 40; 50; 60; 70; 80 ] = Some 20.
Proof. vm_compute. reflexivity. Qed.

(* `i32.const 0 ; call 3 ; i32.load`, function 3 taking one value and leaving
   one: the first call leaves `stub_val 0 0 = 3`, and the load at 3 reads the
   memory the call left (`stub_mem 0`), not the image. *)
Example a_call_leaves_what_the_oracle_says :
  ref_top 50 [ 65; 0; 16; 3; 40; 2; 0; 11 ] [(3, 1, 1)] [] [ 9; 9; 9; 9; 9; 9; 9; 9 ]
  = Some (stub_mem 0 3 + 256 * stub_mem 0 4 + 65536 * stub_mem 0 5 + 16777216 * stub_mem 0 6)
  /\ stub_mem 0 4 = 13 /\ stub_mem 0 8 = 26 /\ stub_mem 0 5 = 0.
Proof. vm_compute. repeat split; reflexivity. Qed.

(* The same body from a state whose first call is number 5: the call leaves
   `stub_val 5 0 = 58`, and the load reads the memory call 5 left. And
   `local.get 0 ; i32.load` from a state whose memory is the words of call 2
   (`-2` given 3): the word at 8 is `stub_word 2 2 = 40`, not the image's. *)
Example a_state_names_its_first_call_and_its_memory :
  ref_top 50 [ 65; 0; 16; 3; 40; 2; 0; 11 ] [(3, 1, 1)] [(-1, 5)] [ 9; 9; 9; 9; 9; 9; 9; 9 ]
  = Some (stub_mem 5 58 + 256 * stub_mem 5 59 + 65536 * stub_mem 5 60 + 16777216 * stub_mem 5 61)
  /\ stub_val 5 0 = 58
  /\ ref_top 50 [ 32; 0; 40; 2; 0; 11 ] [] [(0, 8); (-2, 3)] [ 9; 9; 9; 9; 9; 9; 9; 9; 9; 9; 9; 9 ] = Some 40
  /\ ref_top 50 [ 32; 0; 40; 2; 0; 11 ] [] [(0, 8)] [ 9; 9; 9; 9; 9; 9; 9; 9; 9; 9; 9; 9 ] = Some 151587081.
Proof. vm_compute. repeat split; reflexivity. Qed.

(* The instructions given a meaning here, each on one pair of operands:
   `i32.const a ; i32.const b ; <op>` (or one operand). The numbers on the
   right are what the instruction is specified to leave. *)
Definition bin32 (op a b : Z) : option Z := ref_top 20 [ 32; 0; 32; 1; op; 11 ] [] [(0, a); (1, b)] [].
Definition un32 (op a : Z) : option Z := ref_top 20 [ 32; 0; op; 11 ] [] [(0, a)] [].

Example the_meanings_given_here :
  bin32 115 12 10 = Some 6                                  (* xor *)
  /\ bin32 112 17 5 = Some 2                                (* rem_u *)
  /\ bin32 111 4294967289 3 = Some 4294967295               (* rem_s: -7 rem 3 = -1 *)
  /\ bin32 109 4294967289 2 = Some 4294967293               (* div_s: -7 / 2 = -3 *)
  /\ bin32 117 4294967280 2 = Some 4294967292               (* shr_s: -16 >> 2 = -4 *)
  /\ bin32 119 2147483649 1 = Some 3                        (* rotl *)
  /\ bin32 120 3 1 = Some 2147483649                        (* rotr *)
  /\ bin32 119 5 32 = Some 5                                (* a rotation by the width *)
  /\ un32 103 1 = Some 31 /\ un32 103 0 = Some 32           (* clz *)
  /\ un32 104 8 = Some 3 /\ un32 104 0 = Some 32            (* ctz *)
  /\ un32 105 4294967295 = Some 32 /\ un32 105 5 = Some 2   (* popcnt *)
  /\ un32 192 128 = Some 4294967168                         (* extend8_s: -128 *)
  /\ un32 193 32767 = Some 32767                            (* extend16_s *)
  /\ bin32 133 5 3 = Some 6                                 (* i64.xor *)
  /\ bin32 135 18446744073709551600 2 = Some 18446744073709551612   (* i64.shr_s *)
  /\ bin32 137 9223372036854775809 1 = Some 3               (* i64.rotl *)
  /\ bin32 130 17 5 = Some 2                                (* i64.rem_u *)
  /\ un32 122 0 = Some 64 /\ un32 121 1 = Some 63           (* i64.ctz, i64.clz *)
  /\ un32 196 2147483648 = Some 18446744071562067968.       (* i64.extend32_s *)
Proof. vm_compute. repeat split; reflexivity. Qed.

(* The control on the loop above. Read as a block, the body runs once and
   leaves 4, not 10: noticed by a different number. With its branch one
   label further out, the branch leaves the function with nothing on the
   stack: noticed by no number. The body as it is: not noticed. And in a
   fuel the body as it is does not end in, nothing is compared. *)
Definition ex_want : Z :=
  match ref_sum 200 (image_of []) (ex_loop, [], (1, 0), [(0, 4)], 0) with Some z => z | None => 0 end.

Definition ex_states : list tcase := [ (ex_loop, [], (1, 0), [(0, 4)], ex_want) ].

Definition ex_wrong : list (list Z * (Z * Z) * list tcase) :=
  [ ([ 2; 64; 32; 1; 32; 0; 106; 33; 1; 32; 0; 65; 1; 107; 34; 0; 13; 0; 11; 32; 1; 11 ], (0, 2), ex_states);
    ([ 3; 64; 32; 1; 32; 0; 106; 33; 1; 32; 0; 65; 1; 107; 34; 0; 13; 1; 11; 32; 1; 11 ], (16, 1), ex_states);
    (ex_loop, (0, 2), ex_states);
    (ex_loop, (0, 9), ex_states) ].

(* The last two are the body as it is, so not noticed: the run comes to the
   loop's head four times (0: it was tried), and not nine times (4). *)
Example a_wrong_loop_is_noticed :
  noticed_how 200 [] ex_wrong = [1; 2; 0; 4] /\ noticed_how 5 [] ex_wrong = [3; 3; 3; 3].
Proof. vm_compute. split; reflexivity. Qed.

(* A body with a call whose callee is not told is not read as a tree. *)
Example a_call_is_not_read :
  ref_why 50 (image_of []) ([ 32; 0; 16; 5; 11 ], [], (1, 0), [(0, 1)], 0) = 4.
Proof. vm_compute. reflexivity. Qed.
