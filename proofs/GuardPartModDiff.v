(* Almide trust spine — the module's own execution, put against real engines.

   GuardPartModExec.v's `mfun` is this development's statement of how a
   module's function runs WITH its calls: a call runs the function called,
   from a frame of the operands, zeros and an empty stack, and hands back
   what that leaves. The heap theorems (GuardPartHeap*.v) are about `mfun`
   over the trees a module is read into (GuardProvClosed.v's
   `module_trees`), one call after another from the state the one before
   ended with. Nothing ties `mfun` to a WebAssembly engine but reading it.
   This file is what a test of that needs on the kernel's side
   (scripts/probe-yardstick/mod_follow.py writes the statements):

     sstep        a step of a test: a call of one of the module's functions
                  with operands that are constants or the results of calls
                  before it; a store of four bytes (what code between two
                  calls does); a `global.set`.
     run_steps    the steps one after another: each call is `mfun` over the
                  trees, from the memory and the globals the step before
                  left and the operands as the function's first locals.
     mod_all      for every list of steps of a test: the steps run from the
                  memory an image gives and the globals a list gives, and
                  everything they leave folded into ONE number -- every
                  result in order, every global, every byte of the page of
                  memory (as GuardWasmRefDiff.v folds).
     mod_reads    of the bytes of the module the engine ran: every function
                  the test reaches has a tree in `module_trees`, the globals
                  start as the list says (GuardFunction.v's `module_global`),
                  and its one data segment lies at address 0 and is the
                  image.

   So a statement the script writes says, of one module an engine ran: the
   kernel reads THOSE BYTES into trees, and `mfun` over those trees, from
   the memory and the globals those bytes start with, through each list of
   calls, leaves the number the engine returned -- or ends in a trap where
   the engine trapped.

   The environment of these runs (`page1`): `memory.size` answers one page,
   and the sixth thing a function asks of the environment fails -- in the
   allocator that is its `memory.grow`, after `memory.size` five times
   (GuardPartAllocTree.v), and the engine's module has one page and may not
   grow. No other function of a test asks the environment anything.

   NOT A THEOREM about engines: a test, over the modules and the steps the
   script chose. Where `mfun` goes on and the engine traps for another
   reason (an address past the page) the two differ, and the statement does
   not compile. *)

From Stdlib Require Import ZArith List Bool FMapPositive.
From Stdlib Require Uint63.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardWasmRefDiff.
Import ListNotations.
Open Scope Z_scope.

(* ── the environment of a test ── *)

Definition page1 : orc :=
  mkO (fun _ _ => 0) (fun _ _ => 0) (fun k _ => if (k <? 5)%nat then 1 else 4294967295).

(* ── the steps ── *)

Inductive sarg : Type :=
  | AConst (v : Z)
  | ARes (k : nat).

Inductive sstep : Type :=
  | SCall (f : Z) (args : list sarg) (nres : nat)
  | SStore (a : sarg) (off : Z) (v : sarg)
  | SGlo (g : Z) (v : sarg).

Definition sval (res : list Z) (a : sarg) : Z :=
  match a with AConst v => v | ARes k => nth k res 0 end.

(* A function's locals when it is entered: its operands, then zeros. *)
Definition args_loc (vs : list Z) (i : Z) : Z := if 0 <=? i then nth (Z.to_nat i) vs 0 else 0.

Definition set_glo (g : Z -> Z) (x v : Z) : Z -> Z := fun y => if y =? x then v else g y.

(* Where the steps end: the results, the memory and the globals; or the step
   that trapped, ran out of fuel, or had no answer. *)
Inductive send : Type :=
  | SEnd (res : list Z) (m g : Z -> Z)
  | STrap (k : nat)
  | SFuel (k : nat)
  | SNone (k : nat).

Fixpoint run_steps (trees : Z -> option (list node)) (d fuel : nat) (steps : list sstep) (k : nat)
                   (res : list Z) (m g : Z -> Z) : send :=
  match steps with
  | [] => SEnd res m g
  | SCall f args nres :: r =>
      match mfun uo_real bo_real trees [] (fun _ => page1) (fun _ _ => 0) d fuel [] f
                 (mkC (args_loc (map (sval res) args)) [] m g 0%nat) with
      | Some (_, OTrap) => STrap k
      | Some (_, OFuel) => SFuel k
      | Some (_, o) =>
          match end_state o with
          | Some sf => run_steps trees d fuel r (S k) (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
          | None => SNone k
          end
      | None => SNone k
      end
  | SStore a off v :: r =>
      run_steps trees d fuel r (S k) res (mstore m 4 (u32 (sval res a) + off) (sval res v)) g
  | SGlo x v :: r => run_steps trees d fuel r (S k) res m (set_glo g x (sval res v))
  end.

(* ── everything the steps leave, as one number ── *)

Definition steps_sum (ng : nat) (e : send) : option Z :=
  match e with
  | SEnd res m g =>
      let h1 := fold_left fold1 res 0 in
      let h2 := sum_glo ng g 0 h1 in
      Some (fold1 h2 (Uint63.to_Z (sum_mem (Z.to_nat CK) m 0 (Uint63.of_Z 0))))
  | _ => None
  end.

(* 0: a state; 1: a trap; 2: out of fuel; 3: no answer (a function without a
   tree, or out of depth). *)
Definition steps_why (e : send) : Z :=
  match e with SEnd _ _ _ => 0 | STrap _ => 1 | SFuel _ => 2 | SNone _ => 3 end.

Definition mod_ends (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z)) (cases : list (list sstep))
  : list send :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun steps => run_steps (tab T) d fuel steps 0%nat [] (rbyte im) (rlook glos)) cases.

Definition mod_all (d fuel ng : nat) (wasm img : list Z) (glos : list (Z * Z)) (cases : list (list sstep))
  : list (option Z) :=
  map (steps_sum ng) (mod_ends d fuel wasm img glos cases).

Definition mod_whys (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z)) (cases : list (list sstep))
  : list Z :=
  map steps_why (mod_ends d fuel wasm img glos cases).

(* ── the module the engine ran, read ── *)

Fixpoint list_eqb (a b : list Z) : bool :=
  match a, b with
  | [], [] => true
  | x :: a', y :: b' => (x =? y) && list_eqb a' b'
  | _, _ => false
  end.

(* The data section: one segment, active, of memory 0, at the constant
   address 0 (`0x00 ; i32.const 0 ; end`), holding `img`. *)
Definition data_is (bs img : list Z) : bool :=
  match bs with
  | 1 :: 0 :: 65 :: 0 :: 11 :: r =>
      match uleb 5 r with
      | Some (n, r') => (n =? Z.of_nat (length img)) && list_eqb r' img
      | None => false
      end
  | _ => false
  end.

Definition mod_reads (wasm img : list Z) (glos : list (Z * Z)) (fs : list Z) : bool :=
  match module_sections wasm with
  | Some ss =>
      let T := module_trees wasm in
      forallb (fun f => match tab T f with Some _ => true | None => false end) fs
      && forallb (fun gv => match module_global wasm (fst gv) with Some v => v =? snd gv | None => false end) glos
      && data_is (section_of 11 ss) img
  | None => false
  end.

(* ── the comparison ── *)

(* A number where the engine left that number; no state where the engine
   trapped. *)
Definition same_t1 (a b : option Z) : bool :=
  match a, b with
  | Some x, Some y => x =? y
  | None, None => true
  | _, _ => false
  end.

Fixpoint same_t (a b : list (option Z)) : bool :=
  match a, b with
  | [], [] => true
  | x :: a', y :: b' => same_t1 x y && same_t a' b'
  | _, _ => false
  end.

Fixpoint differ_t (a b : list (option Z)) : Z :=
  match a, b with
  | x :: a', y :: b' => (if same_t1 x y then 0 else 1) + differ_t a' b'
  | [], [] => 0
  | _, _ => 1000000
  end.

Definition count_why (w : Z) (p : list Z) : Z := Z.of_nat (length (filter (fun v => v =? w) p)).

(* ── an example the kernel computes here ── *)

(* A module of one function, `(func (param i32) (result i32) local.get 0
   i32.const 1 i32.add)`, one page of memory, no global, and a data segment
   of three bytes at 0. Its function at 5 leaves 6, and the memory is the
   image. *)
Definition ex_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0;
    1; 6; 1; 96; 1; 127; 1; 127;
    3; 2; 1; 0;
    5; 4; 1; 1; 1; 1;
    10; 9; 1; 7; 0; 32; 0; 65; 1; 106; 11;
    11; 9; 1; 0; 65; 0; 11; 3; 7; 8; 9 ].

Example ex_reads : mod_reads ex_mod [7; 8; 9] [] [0] = true.
Proof. vm_compute. reflexivity. Qed.

Example ex_runs :
  mod_whys 4 100 ex_mod [7; 8; 9] [] [[SCall 0 [AConst 5] 1]; [SCall 0 [AConst 5] 1; SCall 0 [ARes 0] 1]]
  = [0; 0].
Proof. vm_compute. reflexivity. Qed.

Example ex_number :
  mod_all 4 100 0 ex_mod [7; 8; 9] [] [[SCall 0 [AConst 5] 1]]
  = [Some (fold1 (fold1 0 6)
                 (Uint63.to_Z (sum_mem (Z.to_nat CK) (rbyte (image_of [7; 8; 9])) 0 (Uint63.of_Z 0))))].
Proof. vm_compute. reflexivity. Qed.

Print Assumptions ex_reads.
Print Assumptions ex_runs.
(* `ex_number`, and every statement the script writes, stands on the
   machine's 63-bit numbers besides (`sum_mem` folds the page in them, as
   GuardWasmRefDiff.v does): operations the kernel computes with and
   `Print Assumptions` lists as assumed. *)
