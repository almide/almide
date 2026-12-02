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

   The environment of these runs (`pages n`): `memory.size` answers `n`
   pages, and the sixth thing a function asks of the environment fails -- in
   the allocator that is its `memory.grow`, after `memory.size` five times
   (GuardPartAllocTree.v). `mod_reads` reads `n` off the module's bytes: its
   one memory is `n` pages and may not grow. No other function of a test
   asks the environment anything.

   WHERE THE MODEL AND AN ENGINE PART, as numbers (the script prints them):
     - an address past the end of memory: the model's memory is every
       address, so `mfun` goes on where an engine traps. The script keeps
       such cases apart (a test of them is not a statement of agreement: it
       says the engine trapped in every one, and prints how `mfun` ends).
     - an environment that answers more memory than there is: `mfun` told
       one page more ends in a state where the engine, at the end of its
       memory, traps (`mod_whys` under `pages (n + 1)`).

   WHY THERE IS NO STATE (`why_deep`, `mod_deep`). Inside `mfun` a call
   whose callee has no state -- it trapped, ran out of fuel, was out of
   depth -- is a TRAP of the caller: so "no state where the engine trapped"
   would count a callee out of fuel as agreement. `why_deep` follows the
   failed calls DOWN to the function they end in: 1 when that function's own
   run ends in a trap at an instruction that is no call, 2 when fuel ran out
   there, 3 when depth did or the function has no tree, 4 otherwise (a call
   that failed though its callee ended; a call through the table). The
   statement of a test in a memory that cannot grow asks every case to be a
   state or 1 (`deep_clean`), and the STEP
   at which each case has no state to be the step the engine trapped at
   (`deep_steps`, against what the script reads off the engine's runs of
   every shorter list of the same steps).

   A MEMORY THAT GROWS (`grows`, `run_gsteps`, `mod_all_g`). The tests above
   run in a memory that may not grow, so the allocator's `memory.grow` only
   ever fails in them. Here the module's memory may grow, and a call's
   environment answers that it does: `memory.size` is the pages there are,
   `memory.grow` answers that size (it did not fail) and hands back THE
   MEMORY THE CALL WAS ENTERED WITH -- GuardPartHeapAlloc.v's premise
   `al_room`, second half, for a call that has written nothing before its
   allocator grows. How many pages there are is not the model's to know: the
   script says it after a step (`GPages`), the kernel folds what it was told
   and the engine folds its own `memory.size` at that place, so a told
   number the engine's memory does not have is a disagreement.

   THE START A MODULE SHIPS WITH (`ships_as`). The tests above start in an
   image the script made, with every global 4096. One kind of test starts
   where the shipped module does: `ships_as` says of the SHIPPED module's
   bytes that the test's image is the memory its data segments leave
   (GuardPartSegs.v's `module_segs` and `lay`: the definitions
   GuardPartHeapStart.v's `module_heap_start` reads a module's data by), that
   the test's globals start as the shipped module's do, and that its memory
   starts with the shipped module's pages. With `mod_reads` of the engine's
   module over the same image, globals and pages: the engine's module starts
   in the shipped module's memory and globals.

   NOT A THEOREM about engines: a test, over the modules and the steps the
   script chose. *)

From Stdlib Require Import ZArith List Bool FMapPositive.
From Stdlib Require Uint63.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardWasmRefDiff GuardPartSegs.
Import ListNotations.
Open Scope Z_scope.

(* ── the environment of a test ── *)

Definition pages (n : Z) : orc :=
  mkO (fun _ _ => 0) (fun _ _ => 0) (fun k _ => if (k <? 5)%nat then n else 4294967295).

Definition page1 : orc := pages 1.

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

Fixpoint run_steps (E : orc) (trees : Z -> option (list node)) (d fuel : nat) (steps : list sstep) (k : nat)
                   (res : list Z) (m g : Z -> Z) : send :=
  match steps with
  | [] => SEnd res m g
  | SCall f args nres :: r =>
      match mfun uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) d fuel [] f
                 (mkC (args_loc (map (sval res) args)) [] m g 0%nat) with
      | Some (_, OTrap) => STrap k
      | Some (_, OFuel) => SFuel k
      | Some (_, o) =>
          match end_state o with
          | Some sf => run_steps E trees d fuel r (S k) (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
          | None => SNone k
          end
      | None => SNone k
      end
  | SStore a off v :: r =>
      run_steps E trees d fuel r (S k) res (mstore m 4 (u32 (sval res a) + off) (sval res v)) g
  | SGlo x v :: r => run_steps E trees d fuel r (S k) res m (set_glo g x (sval res v))
  end.

(* ── everything the steps leave, as one number ── *)

Definition steps_sum (pg : Z) (ng : nat) (e : send) : option Z :=
  match e with
  | SEnd res m g =>
      let h1 := fold_left fold1 res 0 in
      let h2 := sum_glo ng g 0 h1 in
      Some (fold1 h2 (Uint63.to_Z (sum_mem (Z.to_nat (CK * pg)) m 0 (Uint63.of_Z 0))))
  | _ => None
  end.

(* 0: a state; 1: a trap; 2: out of fuel; 3: no answer (a function without a
   tree, or out of depth). *)
Definition steps_why (e : send) : Z :=
  match e with SEnd _ _ _ => 0 | STrap _ => 1 | SFuel _ => 2 | SNone _ => 3 end.

Definition mod_ends (E : orc) (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z))
                    (cases : list (list sstep)) : list send :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun steps => run_steps E (tab T) d fuel steps 0%nat [] (rbyte im) (rlook glos)) cases.

(* The memory is `pg` pages: what the environment answers, and how far the
   bytes are folded. *)
Definition mod_all (d fuel : nat) (pg : Z) (ng : nat) (wasm img : list Z) (glos : list (Z * Z))
                   (cases : list (list sstep)) : list (option Z) :=
  map (steps_sum pg ng) (mod_ends (pages pg) d fuel wasm img glos cases).

(* How the cases end when the environment answers `told` pages. *)
Definition mod_whys (told : Z) (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z))
                    (cases : list (list sstep)) : list Z :=
  map steps_why (mod_ends (pages told) d fuel wasm img glos cases).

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

(* The memory section: one memory, of `pg` pages at the least and at the
   most (`pg` under 128: one byte each). *)
Definition mem_is (bs : list Z) (pg : Z) : bool := (0 <? pg) && (pg <? 128) && list_eqb bs [1; 1; pg; pg].

Definition mod_reads (wasm img : list Z) (glos : list (Z * Z)) (fs : list Z) (pg : Z) : bool :=
  match module_sections wasm with
  | Some ss =>
      let T := module_trees wasm in
      forallb (fun f => match tab T f with Some _ => true | None => false end) fs
      && forallb (fun gv => match module_global wasm (fst gv) with Some v => v =? snd gv | None => false end) glos
      && data_is (section_of 11 ss) img
      && mem_is (section_of 5 ss) pg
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

(* The engine trapped in every case. *)
Definition all_none (a : list (option Z)) : bool :=
  forallb (fun x => match x with None => true | Some _ => false end) a.

(* The engine answered a number in every case: what the statement of a test
   in a memory that grows asks besides the numbers -- such a test follows no
   trap down the calls, so it is stated of cases without one. *)
Definition all_some (a : list (option Z)) : bool :=
  forallb (fun x => match x with Some _ => true | None => false end) a.

(* ── why there is no state, followed down the calls ── *)

Definition last_ev (tr : trace) : option (nat * cst) :=
  match rev tr with e :: _ => Some e | [] => None end.

Fixpoint why_deep (E : orc) (trees : Z -> option (list node)) (d fuel : nat) (path : list nat) (f : Z)
                  (s0 : cst) : Z :=
  match d with
  | O => 3
  | S d' =>
      match mfun uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) (S d') fuel path f s0 with
      | None => 3
      | Some (_, OFuel) => 2
      | Some (tr, OTrap) =>
          match last_ev tr, trees f with
          | Some (pos, y), Some tree =>
              match List.find (fun c => Nat.eqb (fst (fst (fst c))) pos) (calls tree) with
              | Some (_, x, np, _) =>
                  if 0 <=? x then
                    match trees x with
                    | Some _ =>
                        let w := why_deep E trees d' fuel (cev y :: path) x (frame np y) in
                        if w =? 0 then 4 else w
                    | None => 4
                    end
                  else 4
              | None => 1
              end
          | _, _ => 4
          end
      | Some _ => 0
      end
  end.

(* How a list of steps ends: (0, -1) in a state; else the reason of the step
   that has none, followed down, and that step's number. *)
Fixpoint steps_deep (E : orc) (trees : Z -> option (list node)) (d fuel : nat) (steps : list sstep) (k : Z)
                    (res : list Z) (m g : Z -> Z) : Z * Z :=
  match steps with
  | [] => (0, -1)
  | SCall f args nres :: r =>
      let s0 := mkC (args_loc (map (sval res) args)) [] m g 0%nat in
      match mfun uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) d fuel [] f s0 with
      | Some (_, o) =>
          match end_state o with
          | Some sf => steps_deep E trees d fuel r (k + 1) (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
          | None => (why_deep E trees d fuel [] f s0, k)
          end
      | None => (3, k)
      end
  | SStore a off v :: r =>
      steps_deep E trees d fuel r (k + 1) res (mstore m 4 (u32 (sval res a) + off) (sval res v)) g
  | SGlo x v :: r => steps_deep E trees d fuel r (k + 1) res m (set_glo g x (sval res v))
  end.

Definition mod_deep (told : Z) (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z))
                    (cases : list (list sstep)) : list (Z * Z) :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun steps => steps_deep (pages told) (tab T) d fuel steps 0 [] (rbyte im) (rlook glos)) cases.

(* Every case a state, or a trap at an instruction that is no call. *)
Definition deep_clean (l : list (Z * Z)) : bool := forallb (fun p => (fst p =? 0) || (fst p =? 1)) l.

Definition deep_steps (l : list (Z * Z)) : list Z := map snd l.

Definition count_deep (w : Z) (l : list (Z * Z)) : Z := Z.of_nat (length (filter (fun p => fst p =? w) l)).

(* The places at which two lists of numbers differ. *)
Fixpoint differ_z (a b : list Z) : Z :=
  match a, b with
  | x :: a', y :: b' => (if x =? y then 0 else 1) + differ_z a' b'
  | [], [] => 0
  | _, _ => 1000000
  end.

(* What a test's statement asks of the reasons and the steps, computed once:
   no case out of fuel or depth anywhere down its calls, and no state at the
   step the engine trapped at (`es`: that step a case, -1 where it did not
   trap). *)
Definition deep_ok (l : list (Z * Z)) (es : list Z) : bool := deep_clean l && list_eqb (deep_steps l) es.

(* ── the function a trap is in ── *)

(* `why_deep`, and beside the reason THE FUNCTION whose own instruction (no
   call) has no state: (1, f) there; with every other reason, -1. *)
Fixpoint where_deep (E : orc) (trees : Z -> option (list node)) (d fuel : nat) (path : list nat) (f : Z)
                    (s0 : cst) : Z * Z :=
  match d with
  | O => (3, -1)
  | S d' =>
      match mfun uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) (S d') fuel path f s0 with
      | None => (3, -1)
      | Some (_, OFuel) => (2, -1)
      | Some (tr, OTrap) =>
          match last_ev tr, trees f with
          | Some (pos, y), Some tree =>
              match List.find (fun c => Nat.eqb (fst (fst (fst c))) pos) (calls tree) with
              | Some (_, x, np, _) =>
                  if 0 <=? x then
                    match trees x with
                    | Some _ =>
                        let w := where_deep E trees d' fuel (cev y :: path) x (frame np y) in
                        if fst w =? 0 then (4, -1) else w
                    | None => (4, -1)
                    end
                  else (4, -1)
              | None => (1, f)
              end
          | _, _ => (4, -1)
          end
      | Some _ => (0, -1)
      end
  end.

(* How a list of steps ends: (0, -1, -1) in a state; else the reason of the
   step that has none, that step's number, and the function. *)
Fixpoint steps_where (E : orc) (trees : Z -> option (list node)) (d fuel : nat) (steps : list sstep) (k : Z)
                     (res : list Z) (m g : Z -> Z) : Z * Z * Z :=
  match steps with
  | [] => (0, -1, -1)
  | SCall f args nres :: r =>
      let s0 := mkC (args_loc (map (sval res) args)) [] m g 0%nat in
      match mfun uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) d fuel [] f s0 with
      | Some (_, o) =>
          match end_state o with
          | Some sf => steps_where E trees d fuel r (k + 1) (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
          | None => let w := where_deep E trees d fuel [] f s0 in (fst w, k, snd w)
          end
      | None => (3, k, -1)
      end
  | SStore a off v :: r =>
      steps_where E trees d fuel r (k + 1) res (mstore m 4 (u32 (sval res a) + off) (sval res v)) g
  | SGlo x v :: r => steps_where E trees d fuel r (k + 1) res m (set_glo g x (sval res v))
  end.

Definition mod_where (told : Z) (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z))
                     (cases : list (list sstep)) : list (Z * Z * Z) :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun steps => steps_where (pages told) (tab T) d fuel steps 0 [] (rbyte im) (rlook glos)) cases.

(* What a test's statement asks where THE ENGINE'S TRAP WAS READ (its reason
   and the function it stopped in, of the engine's own report): what
   `deep_ok` asks; that the function `mfun` has no state in is the function
   the engine stopped in (`efs`: that function a case, -1 where it did not
   trap); and that the engine's reason is the one instruction `mfun` traps at
   (`ews`: 1 where the engine said `unreachable`, -1 where it did not trap --
   another number, an address out of bounds among them, does not compile). *)
Definition where_ok (l : list (Z * Z * Z)) (es efs ews : list Z) : bool :=
  forallb (fun p => (fst (fst p) =? 0) || (fst (fst p) =? 1)) l
  && list_eqb (map (fun p => snd (fst p)) l) es
  && list_eqb (map snd l) efs
  && list_eqb (map (fun p => if fst (fst p) =? 1 then 1 else -1) l) ews.

(* Where the engine's reason for a trap is AN ADDRESS OUT OF BOUNDS (`ews`: 2)
   the reference run has nothing to say of the place: its memory is every
   address, a load or a store past the end of the engine's memory goes on in
   it, and the instruction it then has no state at is another one. Of such a
   case this asks only what `deep_ok` asks (`mfun` has no state at the step
   the engine trapped at, by a trap) -- NEITHER THE FUNCTION NOR THE REASON;
   of every other case, what `where_ok` asks. *)
Definition where_part (l : list (Z * Z * Z)) (es efs ews : list Z) : bool :=
  forallb (fun p => (fst (fst p) =? 0) || (fst (fst p) =? 1)) l
  && list_eqb (map (fun p => snd (fst p)) l) es
  && Nat.eqb (length l) (length efs) && Nat.eqb (length l) (length ews)
  && forallb (fun pe => let p := fst (fst pe) in
                        if snd pe =? 2 then fst (fst p) =? 1
                        else (snd p =? snd (fst pe)) && ((if fst (fst p) =? 1 then 1 else -1) =? snd pe))
             (combine (combine l efs) ews).

(* Of the traps the engine reports at an address out of bounds: in how many
   the function `mfun` has no state in is the function the engine stopped in.
   A number, and no statement. *)
Definition oob_same (l : list (Z * Z * Z)) (efs ews : list Z) : nat :=
  length (filter (fun pe => (snd pe =? 2) && (snd (fst (fst pe)) =? snd (fst pe))) (combine (combine l efs) ews)).

(* ── the first access past the end of memory ──

   The reference run's memory is every address. THE FIRST LOAD, STORE, COPY OR
   FILL OF THE MODULE'S OWN EXECUTION THAT REACHES PAST `lim` BYTES -- the
   function's own instructions and, at each call it entered, the callee's, in
   the order they ran -- is where an engine whose memory ends there stops:
   up to that access the two run the same. `oob_fun`: the function that access
   is in (`None`: there is none). It reads the execution `mfun` gives; a
   number the kernel computes, of which NOTHING IS PROVED. *)

(* Whether an instruction that is not control, come to with `stk`, reads or
   writes a byte at or past `lim`. A copy or a fill of no byte reaches past
   it when it starts past it. *)
Definition past (lim : Z) (i : plain) (stk : list Z) : bool :=
  match i with
  | QLoad op ofs =>
      match stk with
      | a :: _ => lim <? u32 a + ofs + match width op with Some w => w | None => 0 end
      | _ => false
      end
  | QStore op ofs =>
      match stk with
      | _ :: a :: _ => lim <? u32 a + ofs + match width op with Some w => w | None => 0 end
      | _ => false
      end
  | QCopy =>
      match stk with
      | n :: sr :: d :: _ => (lim <? u32 d + u32 n) || (lim <? u32 sr + u32 n)
      | _ => false
      end
  | QFill =>
      match stk with
      | n :: _ :: d :: _ => lim <? u32 d + u32 n
      | _ => false
      end
  | _ => false
  end.

Fixpoint oob_fun (E : orc) (trees : Z -> option (list node)) (lim : Z) (d fuel : nat) (path : list nat) (f : Z)
                 (s0 : cst) : option Z :=
  match d with
  | O => None
  | S d' =>
      match mfun uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) (S d') fuel path f s0, trees f with
      | Some (tr, _), Some tree =>
          (fix scan (t : trace) : option Z :=
             match t with
             | [] => None
             | (pos, y) :: r =>
                 match List.find (fun qi => Nat.eqb (fst qi) pos) (plains tree) with
                 | Some (_, i) => if past lim i (cstk y) then Some f else scan r
                 | None =>
                     match List.find (fun c => Nat.eqb (fst (fst (fst c))) pos) (calls tree) with
                     | Some (_, x, np, _) =>
                         match (if 0 <=? x
                                then match trees x with
                                     | Some _ => oob_fun E trees lim d' fuel (cev y :: path) x (frame np y)
                                     | None => None
                                     end
                                else None) with
                         | Some g => Some g
                         | None => scan r
                         end
                     | None => scan r
                     end
                 end
             end) tr
      | _, _ => None
      end
  end.

(* Of a list of steps, the function of the first access past `lim` in THE
   STEP NUMBER `k` (a call: the steps before it are run to their states);
   -1 when there is none, when a step before has no state, or when step `k`
   is no call. *)
Fixpoint steps_oob (E : orc) (trees : Z -> option (list node)) (lim : Z) (d fuel : nat) (steps : list sstep)
                   (i k : Z) (res : list Z) (m g : Z -> Z) : Z :=
  match steps with
  | [] => -1
  | SCall f args nres :: r =>
      let s0 := mkC (args_loc (map (sval res) args)) [] m g 0%nat in
      if i =? k then match oob_fun E trees lim d fuel [] f s0 with Some g0 => g0 | None => -1 end
      else
        match mfun uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) d fuel [] f s0 with
        | Some (_, o) =>
            match end_state o with
            | Some sf => steps_oob E trees lim d fuel r (i + 1) k (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
            | None => -1
            end
        | None => -1
        end
  | SStore a ofs v :: r =>
      if i =? k then -1
      else steps_oob E trees lim d fuel r (i + 1) k res (mstore m 4 (u32 (sval res a) + ofs) (sval res v)) g
  | SGlo x v :: r => if i =? k then -1 else steps_oob E trees lim d fuel r (i + 1) k res m (set_glo g x (sval res v))
  end.

(* A case of each: at the step the engine trapped at (`es`), where its reason
   is an address out of bounds (`ews`: 2), the function of the first access
   past the end of a memory of `told` pages; -1 for every other case. *)
Definition mod_oob (told : Z) (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z))
                   (cases : list (list sstep)) (es ews : list Z) : list Z :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun ce => if snd ce =? 2
                 then steps_oob (pages told) (tab T) (told * 65536) d fuel (fst (fst ce)) 0 (snd (fst ce)) []
                                (rbyte im) (rlook glos)
                 else -1)
      (combine (combine cases es) ews).

(* In how many of the traps the engine reports at an address out of bounds
   that function is the one the engine stopped in; and in how many the
   execution has no access past the end at that step. *)
Definition oob_first (l efs ews : list Z) : nat * nat :=
  let rows := filter (fun pe => snd pe =? 2) (combine (combine l efs) ews) in
  (length (filter (fun pe => fst (fst pe) =? snd (fst pe)) rows),
   length (filter (fun pe => fst (fst pe) =? -1) rows)).

(* What the control's statement asks of the exchanged module's numbers `x`:
   they are the engine's for that module (`swapped`), and not all the numbers
   of the module as it shipped (`engine`). *)
Definition ctl_ok (x swapped engine : list (option Z)) : bool := same_t x swapped && (0 <? differ_t x engine).


(* ── a memory that grows ── *)

Definition grows (pg : Z) (m : Z -> Z) : orc := mkO (fun _ => m) (fun _ _ => 0) (fun _ _ => pg).

Inductive gstep : Type :=
  | GDo (s : sstep)
  | GPages (told : Z).

Fixpoint run_gsteps (trees : Z -> option (list node)) (d fuel : nat) (steps : list gstep) (k : nat) (pg : Z)
                    (res : list Z) (m g : Z -> Z) : send :=
  match steps with
  | [] => SEnd res m g
  | GPages told :: r => run_gsteps trees d fuel r (S k) told (res ++ [told]) m g
  | GDo (SCall f args nres) :: r =>
      match mfun uo_real bo_real trees [] (fun _ => grows pg m) (fun _ _ => 0) d fuel [] f
                 (mkC (args_loc (map (sval res) args)) [] m g 0%nat) with
      | Some (_, OTrap) => STrap k
      | Some (_, OFuel) => SFuel k
      | Some (_, o) =>
          match end_state o with
          | Some sf => run_gsteps trees d fuel r (S k) pg (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
          | None => SNone k
          end
      | None => SNone k
      end
  | GDo (SStore a off v) :: r =>
      run_gsteps trees d fuel r (S k) pg res (mstore m 4 (u32 (sval res a) + off) (sval res v)) g
  | GDo (SGlo x v) :: r => run_gsteps trees d fuel r (S k) pg res m (set_glo g x (sval res v))
  end.

(* A case: its steps, and the pages its memory has at the end (how far the
   bytes are folded). The memory starts as `pg0` pages. *)
Definition mod_ends_g (d fuel : nat) (pg0 : Z) (wasm img : list Z) (glos : list (Z * Z))
                      (cases : list (list gstep * Z)) : list send :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun c => run_gsteps (tab T) d fuel (fst c) 0%nat pg0 [] (rbyte im) (rlook glos)) cases.

Fixpoint sums_g (ng : nat) (cases : list (list gstep * Z)) (es : list send) : list (option Z) :=
  match cases, es with
  | c :: cs, e :: r => steps_sum (snd c) ng e :: sums_g ng cs r
  | _, _ => []
  end.

Definition mod_all_g (d fuel : nat) (pg0 : Z) (ng : nat) (wasm img : list Z) (glos : list (Z * Z))
                     (cases : list (list gstep * Z)) : list (option Z) :=
  sums_g ng cases (mod_ends_g d fuel pg0 wasm img glos cases).

Definition mod_whys_g (d fuel : nat) (pg0 : Z) (wasm img : list Z) (glos : list (Z * Z))
                      (cases : list (list gstep * Z)) : list Z :=
  map steps_why (mod_ends_g d fuel pg0 wasm img glos cases).

(* The memory section: one memory, of `pg` pages at the least and `mx` at the
   most. *)
Definition mem_grows (bs : list Z) (pg mx : Z) : bool :=
  (0 <? pg) && (pg <=? mx) && (mx <? 128) && list_eqb bs [1; 1; pg; mx].

Definition mod_reads_g (wasm img : list Z) (glos : list (Z * Z)) (fs : list Z) (pg mx : Z) : bool :=
  match module_sections wasm with
  | Some ss =>
      let T := module_trees wasm in
      forallb (fun f => match tab T f with Some _ => true | None => false end) fs
      && forallb (fun gv => match module_global wasm (fst gv) with Some v => v =? snd gv | None => false end) glos
      && data_is (section_of 11 ss) img
      && mem_grows (section_of 5 ss) pg mx
  | None => false
  end.

(* ── the start a test is given, read OF THE SHIPPED MODULE ── *)

(* The memory section's first memory starts with `pg` pages (a count of one
   byte). *)
Definition mem_starts (bs : list Z) (pg : Z) : bool :=
  match bs with
  | 1 :: _ :: p :: _ => (p =? pg) && (0 <? pg) && (pg <? 128)
  | _ => false
  end.

(* `img` IS the memory the shipped module's data segments leave, from address
   0 to its last byte, and no segment reaches past it (GuardPartSegs.v's
   `module_segs` and `lay`: what the theorem of the heap a module starts with
   reads); each global of `glos` starts in the shipped module as written
   (GuardFunction.v's `module_global`); and the shipped module's memory starts
   with `pg` pages. So a test whose module `mod_reads` with this image, these
   globals and these pages starts in the memory and the globals the shipped
   module starts in. NOT SAID: that the shipped memory may not grow (a test's
   may not). *)
Definition ships_as (shipped img : list Z) (glos : list (Z * Z)) (pg : Z) : bool :=
  match module_sections shipped, module_segs shipped with
  | Some ss, Some segs =>
      forallb (fun s => (0 <=? fst s) && (fst s + Z.of_nat (length (snd s)) <=? Z.of_nat (length img))) segs
      && list_eqb (map (fun i => lay (fun _ => 0) segs (Z.of_nat i)) (seq 0 (length img))) img
      && forallb (fun gv => match module_global shipped (fst gv) with Some v => v =? snd gv | None => false end) glos
      && mem_starts (section_of 5 ss) pg
  | _, _ => false
  end.

(* THE BODIES ARE THE SHIPPED MODULE'S: every function of `fs` the shipped
   module DEFINES (its index at or past the count of that module's function
   imports) has in `wasm` the tree the kernel reads of it in the shipped
   module. A function of `fs` under that count is an import of the shipped
   module: nothing is asked of what stands at its index in `wasm`. *)
Definition bodies_as (shipped wasm : list Z) (fs : list Z) : bool :=
  match module_sections shipped with
  | Some ss =>
      match code_of ss with
      | Some (nimp, _) =>
          let Ts := module_trees shipped in
          let Tw := module_trees wasm in
          forallb (fun f => (f <? Z.of_nat nimp)
                            || match tab Ts f, tab Tw f with
                               | Some a, Some b => tree_eqb a b
                               | _, _ => false
                               end) fs
      | None => false
      end
  | None => false
  end.

(* THE FUNCTIONS REACHED ARE ALL THERE: of every function of `fs` the shipped
   module DEFINES, each call its tree holds is by index (none through the
   table) and of a function of `fs`. With `bodies_as`: an execution of the
   engine's module entered at a function of `fs` comes to no function but
   those of `fs` -- each with the tree the kernel reads of it in the shipped
   module, where the shipped module defines it (under the count of its
   imports it is an import there, and in a module of no import a function
   that traps). *)
Definition fs_closed (shipped : list Z) (fs : list Z) : bool :=
  match module_sections shipped with
  | Some ss =>
      match code_of ss with
      | Some (nimp, _) =>
          let Ts := module_trees shipped in
          forallb (fun f => (f <? Z.of_nat nimp)
                            || match tab Ts f with
                               | Some t => forallb (fun c => (0 <=? snd (fst (fst c)))
                                                             && existsb (Z.eqb (snd (fst (fst c)))) fs) (calls t)
                               | None => false
                               end) fs
      | None => false
      end
  | None => false
  end.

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

Example ex_reads : mod_reads ex_mod [7; 8; 9] [] [0] 1 = true.
Proof. vm_compute. reflexivity. Qed.

Example ex_runs :
  mod_whys 1 4 100 ex_mod [7; 8; 9] [] [[SCall 0 [AConst 5] 1]; [SCall 0 [AConst 5] 1; SCall 0 [ARes 0] 1]]
  = [0; 0].
Proof. vm_compute. reflexivity. Qed.

Example ex_number :
  mod_all 4 100 1 0 ex_mod [7; 8; 9] [] [[SCall 0 [AConst 5] 1]]
  = [Some (fold1 (fold1 0 6)
                 (Uint63.to_Z (sum_mem (Z.to_nat CK) (rbyte (image_of [7; 8; 9])) 0 (Uint63.of_Z 0))))].
Proof. vm_compute. reflexivity. Qed.

(* The same bytes are not read as a module of two pages. *)
Example ex_reads_not : mod_reads ex_mod [7; 8; 9] [] [0] 2 = false.
Proof. vm_compute. reflexivity. Qed.

(* The example's function called on a module that has no function 3: no tree,
   reason 3 at step 0; and its own call, a state. *)
Example ex_deep :
  mod_deep 1 4 100 ex_mod [7; 8; 9] [] [[SCall 0 [AConst 5] 1]; [SCall 3 [AConst 5] 1]] = [(0, -1); (3, 0)].
Proof. vm_compute. reflexivity. Qed.

(* A module of one function, `(func unreachable)`: the function a trap is in,
   and the step; a call of the example module's function is a state. And what
   `where_ok` asks: the engine's step, function and reason -- not another
   function, nor a trap the engine reports as an address out of bounds (2). *)
Definition ex_trap_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0; 1; 4; 1; 96; 0; 0; 3; 2; 1; 0; 10; 5; 1; 3; 0; 0; 11 ].

Example ex_where :
  mod_where 1 4 100 ex_trap_mod [] [] [[SCall 0 [] 0]] = [(1, 0, 0)]
  /\ mod_where 1 4 100 ex_mod [7; 8; 9] [] [[SCall 0 [AConst 5] 1]] = [(0, -1, -1)]
  /\ where_ok [(1, 0, 0); (0, -1, -1)] [0; -1] [0; -1] [1; -1] = true
  /\ where_ok [(1, 0, 0); (0, -1, -1)] [0; -1] [3; -1] [1; -1] = false
  /\ where_ok [(1, 0, 0); (0, -1, -1)] [0; -1] [0; -1] [2; -1] = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

(* A trap the engine reports at an address out of bounds: the function is
   not asked (5 and 9 here), that `mfun` has no state there is; the other
   cases are asked as before. *)
Example ex_where_part :
  where_part [(1, 0, 0); (0, -1, -1); (1, 2, 5)] [0; -1; 2] [0; -1; 9] [1; -1; 2] = true
  /\ where_part [(1, 0, 0); (0, -1, -1); (0, -1, -1)] [0; -1; -1] [0; -1; 9] [1; -1; 2] = false
  /\ where_part [(1, 0, 0); (0, -1, -1); (1, 2, 5)] [0; -1; 2] [3; -1; 9] [1; -1; 2] = false
  /\ where_part [(1, 0, 0)] [0] [0; 1] [1; 1] = false
  /\ oob_same [(1, 0, 0); (0, -1, -1); (1, 2, 5)] [0; -1; 9] [1; -1; 2] = 0%nat
  /\ oob_same [(1, 0, 0); (0, -1, -1); (1, 2, 5)] [0; -1; 5] [1; -1; 2] = 1%nat.
Proof. repeat split; vm_compute; reflexivity. Qed.

(* A module of one function that stores a word at the address it is handed
   (offset 0): past the end of a memory of one page from 65533 on, not at
   65532; and the count beside an engine's report. *)
Definition ex_store_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0; 1; 5; 1; 96; 1; 127; 0; 3; 2; 1; 0; 5; 3; 1; 0; 1;
    10; 11; 1; 9; 0; 32; 0; 65; 7; 54; 2; 0; 11 ].

Example ex_oob :
  mod_oob 1 4 100 ex_store_mod [] [] [[SCall 0 [AConst 65533] 0]; [SCall 0 [AConst 65532] 0]] [0; 0] [2; 2] = [0; -1]
  /\ mod_oob 1 4 100 ex_store_mod [] [] [[SCall 0 [AConst 65533] 0]] [0] [1] = [-1]
  /\ oob_first [0; -1; 7] [0; 3; 7] [2; 2; 1] = (1%nat, 1%nat).
Proof. repeat split; vm_compute; reflexivity. Qed.

(* The example module's own bodies: its function 0 is its function 0; not
   the other module's. *)
Example ex_bodies :
  bodies_as ex_mod ex_mod [0] = true /\ bodies_as ex_trap_mod ex_mod [0] = false
  /\ bodies_as ex_mod ex_mod [1] = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

(* A module of two functions, `(func call 1)` and `(func)`: the two are
   closed under its calls, the second alone too; the first alone is not. *)
Definition ex_call_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0; 1; 4; 1; 96; 0; 0; 3; 3; 2; 0; 0; 10; 9; 2; 4; 0; 16; 1; 11; 2; 0; 11 ].

Example ex_closed :
  fs_closed ex_call_mod [0; 1] = true /\ fs_closed ex_call_mod [1] = true /\ fs_closed ex_call_mod [0] = false
  /\ fs_closed ex_call_mod [0; 2] = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

(* The same bytes are a memory of one page that may not grow to two. *)
Example ex_reads_g : mod_reads_g ex_mod [7; 8; 9] [] [0] 1 1 = true /\ mod_reads_g ex_mod [7; 8; 9] [] [0] 1 2 = false.
Proof. split; vm_compute; reflexivity. Qed.

(* A page count told is folded where it is told. *)
Example ex_pages :
  mod_whys_g 4 100 1 ex_mod [7; 8; 9] [] [([GDo (SCall 0 [AConst 5] 1); GPages 2; GDo (SCall 0 [ARes 1] 1)], 2)] = [0].
Proof. vm_compute. reflexivity. Qed.

(* The example module's own start: its three bytes, its one page. Not with a
   byte changed, a byte short (the segment reaches past), or two pages. *)
Example ex_ships :
  ships_as ex_mod [7; 8; 9] [] 1 = true /\ ships_as ex_mod [7; 8; 0] [] 1 = false
  /\ ships_as ex_mod [7; 8] [] 1 = false /\ ships_as ex_mod [7; 8; 9] [] 2 = false
  /\ ships_as ex_mod [7; 8; 9] [(0, 5)] 1 = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

Print Assumptions ex_reads.
Print Assumptions ex_ships.
Print Assumptions ex_deep.
Print Assumptions ex_where.
Print Assumptions ex_where_part.
Print Assumptions ex_oob.
Print Assumptions ex_bodies.
Print Assumptions ex_closed.
Print Assumptions ex_reads_g.
Print Assumptions ex_pages.
Print Assumptions ex_reads_not.
Print Assumptions ex_runs.
(* `ex_number`, and every statement the script writes, stands on the
   machine's 63-bit numbers besides (`sum_mem` folds the page in them, as
   GuardWasmRefDiff.v does): operations the kernel computes with and
   `Print Assumptions` lists as assumed. *)
