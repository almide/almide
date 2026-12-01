(* Almide trust spine — an execution that follows its calls, put against an
   engine.

   GuardPartBalExec.v and GuardPartBalRuns.v are about executions in which a
   call is a run of the function called (GuardCalleeExec.v's `exec_r`). No
   theorem ties `exec_r` to WebAssembly. Here ONE such execution is something
   an engine can contradict.

   GuardPartBalRuns.v's `bal_orc_run_followed`: a run of the balancing
   routine's tree with the oracle `bal_orc` (written down from the state the
   routine is entered in) that ends in a state IS an execution that follows
   the two rotations into their own runs. This file COMPUTES that run, from
   the routine's own bytes as a module ships them, and folds what it leaves
   -- the value returned and every byte of one page of memory -- into one
   number. scripts/probe-yardstick/bal_follow.py has an engine run the same
   bytes WITH THE TWO ROTATIONS' OWN BYTES as the functions called, from the
   same state, and fold the same. A file of statements compiles when every
   number in it is the engine's.

   What this is evidence of: for the states tried, the execution the theorem
   exhibits ends as the engine's run of the three shipped bodies ends. It is
   a test over those states, not a theorem. *)

From Stdlib Require Import ZArith List Bool FMapPositive.
From Stdlib Require Uint63.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartRepos
  GuardPartBal GuardPartBalExec GuardPartBalRuns GuardWasmRefDiff.
Import ListNotations.
Open Scope Z_scope.

(* The two functions the routine calls take two values and leave one. *)
Definition bal_sig (ra rb x : Z) : option (nat * nat) :=
  if (x =? ra) || (x =? rb) then Some (2%nat, 1%nat) else None.

(* The tree the reader reads from the routine's bytes. *)
Definition bal_read (body : list Z) (ra rb : Z) : option (list node) :=
  parse_body (bal_sig ra rb) (fun _ => None) body.

(* It is the tree the theorems are about, up to the bytes its instructions
   start at, and those bytes rise (GuardPartRepos.v's `same_upto`, of a body
   given apart from a module). *)
Definition bal_is (body : list Z) (ra rb : Z) : bool :=
  match bal_read body ra rb with
  | Some t => tree_eqb t (repos (relab (combine (poss (bal_tree ra rb)) (poss t))) (bal_tree ra rb)) && incb (poss t)
  | None => false
  end.

(* A state: locals 0 and 1 (the table, the node) and, under the name -2, the
   memory -- 0 (or not given): the image, a page that starts with the bytes
   given and is 0 after them; `m + 1`: every word the small number
   GuardWasmRefDiff.v's `stub_mem m` gives. No value on the stack, globals 0,
   no call made yet. *)
Definition bal_start (im : image) (locs : list (Z * Z)) : cst := first_state locs im.

(* Which way the routine goes from it. 0: no rotation; 1 and 3: one (the
   node heavy on the left, on the right); 2 and 4: two (the child leaning the
   other way). *)
Definition bal_path (im : image) (locs : list (Z * Z)) : Z :=
  let s0 := bal_start im locs in
  let m := cmem s0 in
  let t := cloc s0 0 in
  let x := cloc s0 1 in
  if heavy_l m t x then (if lean_l m t x then 2 else 1)
  else if heavy_r m t x then (if lean_r m t x then 4 else 3)
  else 0.

(* The run with the oracle written down from the state, and what it leaves
   as one number: the value on top, then two zeros (where the engine's test
   function folds a count and a log its stand-ins keep: here no stand-in
   runs), then the page of memory. *)
Definition followed_sum (fuel : nat) (im : image) (body : list Z) (ra rb : Z) (locs : list (Z * Z)) : option Z :=
  match bal_read body ra rb with
  | Some tree =>
      let s0 := bal_start im locs in
      let fin := fun s : cst =>
                   match cstk s with
                   | v :: _ =>
                       Some (fold1 (fold1 (fold1 (fold1 0 v) 0) 0)
                                   (Uint63.to_Z (sum_mem (Z.to_nat CK) (cmem s) 0 (Uint63.of_Z 0))))
                   | [] => None
                   end in
      match run uo_real bo_real (bal_orc (cloc s0) (cmem s0) (cglo s0) (cev s0)) fuel tree s0 with
      | (_, ONext s) => fin s
      | (_, ORet s) => fin s
      | (_, OBr _ s) => fin s
      | _ => None
      end
  | None => None
  end.

Definition followed_all (fuel : nat) (img : list Z) (body : list Z) (ra rb : Z) (cases : list (list (Z * Z)))
    : list (option Z) :=
  let im := image_of img in map (followed_sum fuel im body ra rb) cases.

Definition paths_all (img : list Z) (cases : list (list (Z * Z))) : list Z :=
  let im := image_of img in map (bal_path im) cases.

(* How many states two lists of numbers differ in. *)
Fixpoint differ (a b : list (option Z)) : Z :=
  match a, b with
  | x :: r, y :: s => (if same1 x y then 0 else 1) + differ r s
  | _, _ => 0
  end.

(* Of the states that go a way in `ways`, how many the two lists differ in. *)
Fixpoint differ_on (ways : list Z) (p : list Z) (a b : list (option Z)) : Z :=
  match p, a, b with
  | w :: p', x :: r, y :: s =>
      (if existsb (Z.eqb w) ways && negb (same1 x y) then 1 else 0) + differ_on ways p' r s
  | _, _, _ => 0
  end.

Definition count_way (w : Z) (p : list Z) : Z := Z.of_nat (length (filter (Z.eqb w) p)).
