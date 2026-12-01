(* Almide trust spine — the function the insertion is said to be, put against
   real engines.

   GuardPartInsState.v says: every execution of the insert routine that
   follows its calls ends in the memory, and with the slot, that `ins_fun`
   computes from the state it was entered in. Nothing ties "an execution
   that follows its calls" to WebAssembly but reading GuardCalleeExec.v. This
   file is what a test of that needs on the kernel's side
   (scripts/probe-yardstick/ins_follow.py writes the statements):

     parts_are    five bodies -- the insert routine, the comparison, the
                  balancing routine and its two rotations, bytes of a shipped
                  module -- read by the reader the yardstick reads bodies
                  with ARE the five trees the theorems are about (the insert
                  and the balancing routine up to the bytes their
                  instructions start at, GuardPartRepos.v).
     ins_sum      `ins_fun` from a state -- the routine's seven operands and
                  a memory given as an image -- as ONE number: the slot it
                  returns, two zeros (where the engine's test function folds
                  a count and a log its stand-ins keep: here every function
                  called is its own bytes, no stand-in runs) and every byte
                  of the page of memory, folded as GuardWasmRefDiff.v folds.
     ins_depth    how many nodes the insertion goes down from the state.

   A statement written by the script says, of one test: `parts_are` of the
   five bodies, and for every state the number `ins_sum` gives IS the number
   an engine left after running those five bodies, the insert routine called
   with the state's operands in the state's memory.

   NOT A THEOREM about engines: a test, over the states the script chose.
   And not said by it: that the engine ran an execution "that follows its
   calls" in GuardCalleeExec.v's sense -- only that where the theorem says
   such an execution ends, the engine ended. *)

From Stdlib Require Import ZArith List Bool FMapPositive.
From Stdlib Require Uint63.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartRepos
  GuardPartBal GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv
  GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartInsFrame
  GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartInsState
  GuardWasmRefDiff GuardPartBalDiff.
Import ListNotations.
Open Scope Z_scope.

(* What the functions the insert routine calls take and leave. *)
Definition ins_sig (cmp self bal x : Z) : option (nat * nat) :=
  if x =? cmp then Some (2%nat, 1%nat)
  else if x =? self then Some (7%nat, 1%nat)
  else if x =? bal then Some (2%nat, 1%nat)
  else None.

Definition ins_read (body : list Z) (cmp self bal : Z) : option (list node) :=
  parse_body (ins_sig cmp self bal) (fun _ => None) body.

Definition ins_is (body : list Z) (cmp self bal : Z) : bool :=
  match ins_read body cmp self bal with
  | Some t => tree_eqb t (repos (relab (combine (poss (ins_tree cmp self bal)) (poss t))) (ins_tree cmp self bal))
              && incb (poss t)
  | None => false
  end.

(* A body that calls nothing, read: is it this tree? *)
Definition plain_is (body : list Z) (tree : list node) : bool :=
  match parse_body (fun _ => None) (fun _ => None) body with
  | Some t => tree_eqb t tree
  | None => false
  end.

Definition parts_are (ib cb bb rab rbb : list Z) (cmp self bal ra rb : Z) : bool :=
  ins_is ib cmp self bal && plain_is cb cmp_tree && bal_is bb ra rb
  && plain_is rab (rot_tree 44 40) && plain_is rbb (rot_tree 40 44).

(* `ins_fun` from a state, as one number. *)
Definition ins_sum (n : nat) (im : image) (locs : list (Z * Z)) : option Z :=
  let s0 := first_state locs im in
  match ins_fun n (cmem s0) (cloc s0 0) (cloc s0 1) (cloc s0 2) (cloc s0 3) (cloc s0 4) (cloc s0 5) (cloc s0 6) with
  | Some (m', r) =>
      Some (fold1 (fold1 (fold1 (fold1 0 r) 0) 0) (Uint63.to_Z (sum_mem (Z.to_nat CK) m' 0 (Uint63.of_Z 0))))
  | None => None
  end.

Definition ins_all (n : nat) (img : list Z) (cases : list (list (Z * Z))) : list (option Z) :=
  let im := image_of img in map (ins_sum n im) cases.

(* How many nodes the insertion goes down. *)
Fixpoint ins_depth (n : nat) (m : Z -> Z) (t x k2 k3 k4 key : Z) : Z :=
  match n with
  | O => 0
  | S n' =>
      if u32 x =? 0 then 0
      else 1 + ins_depth n' m t
                 (word m (u32 (slot t x)
                          + (if s32 (cmp_val m key (ins_key m t x k2 k3 k4)) <? s32 0 then 40 else 44)))
                 k2 k3 k4 key
  end.

Definition depths_all (n : nat) (img : list Z) (cases : list (list (Z * Z))) : list Z :=
  let im := image_of img in
  map (fun locs => let s0 := first_state locs im in
                   ins_depth n (cmem s0) (cloc s0 0) (cloc s0 1) (cloc s0 2) (cloc s0 3) (cloc s0 4) (cloc s0 6))
      cases.

(* How many of the states go down `d` nodes; `d` or more. *)
Definition count_from (d : Z) (p : list Z) : Z := Z.of_nat (length (filter (fun w => d <=? w) p)).

(* Which way the balancing routine goes at a node, in the memory it is called
   in. 0: no rotation; 1 and 3: one (the node heavy on the left, on the
   right); 2 and 4: two (the child leaning the other way). *)
Definition bal_way (m : Z -> Z) (t x : Z) : Z :=
  if heavy_l m t x then (if lean_l m t x then 2 else 1)
  else if heavy_r m t x then (if lean_r m t x then 4 else 3)
  else 0.

(* The ways of the balancing routine's calls in one insertion, the deepest
   node's first: one for every node gone down. *)
Fixpoint ins_ways (n : nat) (m : Z -> Z) (t x k2 k3 k4 e key : Z) : list Z :=
  match n with
  | O => []
  | S n' =>
      if u32 x =? 0 then []
      else
        let fld := if s32 (cmp_val m key (ins_key m t x k2 k3 k4)) <? s32 0 then 40 else 44 in
        match ins_fun n' m t (word m (u32 (slot t x) + fld)) k2 k3 k4 e key with
        | None => []
        | Some (m2, r2) =>
            ins_ways n' m t (word m (u32 (slot t x) + fld)) k2 k3 k4 e key
            ++ [bal_way (mstore m2 4 (u32 (slot t x) + fld) r2) t x]
        end
  end.

Definition ways_all (n : nat) (img : list Z) (cases : list (list (Z * Z))) : list Z :=
  let im := image_of img in
  flat_map (fun locs => let s0 := first_state locs im in
                        ins_ways n (cmem s0) (cloc s0 0) (cloc s0 1) (cloc s0 2) (cloc s0 3) (cloc s0 4) (cloc s0 5)
                                 (cloc s0 6))
           cases.
