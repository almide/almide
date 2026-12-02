(* GuardPartShareAsk.v -- IS A ROUTINE THAT WRITES IN PLACE CALLED UNDER THE
   QUESTION "IS THIS MINE ALONE"?

   The code a module holds asks that question in one shape: eight
   instructions and an `if`,

       local.get p; global.get g; i32.ge_u;
       local.get p; i32.load 0; i32.const 1; i32.eq;
       i32.and; if

   -- the address in local `p` is at or above a global, and the count word of
   the block there is one. This file COUNTS, in a module's trees, the calls of
   a given function that lie in the THEN arm of such an `if` with nothing
   between the `if` and the call that could undo what was asked: no store, no
   copy, no fill, no `global.set`, no call, no `memory.grow`, and no
   `local.set` or `local.tee` of `p` -- in any instruction that comes before
   the call in the arm (an earlier block, loop or `if` of the arm that holds
   such an instruction anywhere ends the reading; a loop that holds one is
   read as unasked from its start).

     guard_count rv t    three numbers of a tree: the calls of `rv`; those
                         under such a question still standing; and those of
                         them whose two instructions before the call are
                         `local.get p` and a constant (the local asked about
                         is what the call is handed first, for a function of
                         two operands).

   NUMBERS THE KERNEL COMPUTES. NOTHING IS PROVED OF THEM HERE: no theorem
   says that the run comes to such a call with the address at or above the
   global and the count one (that is a theorem about the path from the `if`
   to the call, and it is not written). GuardPartShareRead.v says which of
   the routines themselves read the count or a global. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites.
Import ListNotations.
Open Scope Z_scope.

(* The nodes before, the last first: the eight instructions of the question,
   on one local. *)
Definition judge_tail (pre : list node) : option Z :=
  match pre with
  | NPlain _ (QBin 113) :: NPlain _ (QBin 70) :: NPlain _ (QConst 1) :: NPlain _ (QLoad 40 0)
    :: NPlain _ (QGet p2) :: NPlain _ (QBin 79) :: NPlain _ (QGGet _) :: NPlain _ (QGet p) :: _ =>
      if p =? p2 then Some p else None
  | _ => None
  end.

(* An instruction that may change memory, a global, or local `p`. *)
Definition breaks1 (p : Z) (i : plain) : bool :=
  match i with
  | QStore _ _ | QCopy | QFill | QGSet _ => true
  | QSet x | QTee x => x =? p
  | _ => false
  end.

Fixpoint node_breaks (p : Z) (n : node) : bool :=
  match n with
  | NPlain _ i => breaks1 p i
  | NBlock _ _ b => existsb (node_breaks p) b
  | NLoop _ _ b => existsb (node_breaks p) b
  | NIf _ _ _ t e => existsb (node_breaks p) t || existsb (node_breaks p) e
  | NCall _ _ _ _ => true
  | NOther _ _ _ wm => wm
  | _ => false
  end.

Definition add3 (a b : nat * nat * nat) : nat * nat * nat :=
  ((fst (fst a) + fst (fst b))%nat, (snd (fst a) + snd (fst b))%nat, (snd a + snd b)%nat).

(* `g`: the local a question still standing was asked of. `pre`: the nodes
   before this one in its list, the last first. *)
Fixpoint gwalk1 (rv : Z) (g : option Z) (pre : list node) (n : node) : nat * nat * nat :=
  let walk := fix go (g : option Z) (pre : list node) (ns : list node) : nat * nat * nat :=
                match ns with
                | [] => (0%nat, 0%nat, 0%nat)
                | m :: r =>
                    add3 (gwalk1 rv g pre m)
                         (go (match g with
                              | Some p => if node_breaks p m then None else Some p
                              | None => None
                              end) (m :: pre) r)
                end in
  match n with
  | NCall _ x _ _ =>
      if x =? rv
      then (1%nat,
            match g with Some _ => 1%nat | None => 0%nat end,
            match g, pre with
            | Some p, NPlain _ (QConst _) :: NPlain _ (QGet p') :: _ => if p =? p' then 1%nat else 0%nat
            | _, _ => 0%nat
            end)
      else (0%nat, 0%nat, 0%nat)
  | NBlock _ _ b => walk g [] b
  | NLoop _ _ b =>
      walk (match g with Some p => if existsb (node_breaks p) b then None else Some p | None => None end) [] b
  | NIf _ _ _ t e =>
      add3 (walk (match judge_tail pre with Some p => Some p | None => g end) [] t) (walk g [] e)
  | _ => (0%nat, 0%nat, 0%nat)
  end.

Definition guard_count (rv : Z) (t : list node) : nat * nat * nat := gwalk1 rv None [] (NBlock 0 false t).

(* Over the trees of a module and the functions `rvs`: the three numbers,
   summed. *)
Definition guards_of (MT : list (Z * list node)) (rvs : list Z) : list nat :=
  let s := fold_right (fun rv acc => fold_right (fun ft a => add3 (guard_count rv (snd ft)) a) acc MT)
                      (0%nat, 0%nat, 0%nat) rvs in
  [fst (fst s); snd (fst s); snd s].

(* The question on local 3, then: a call of function 9 handed local 3 and a
   constant (counted three times: a call, under the question, handed the
   local); the same after a store (the question no longer stands); the same
   in the ELSE arm; and handed another local. *)
Example ex_guard :
  let q := [NPlain 0 (QGet 3); NPlain 2 (QGGet 1); NPlain 4 (QBin 79); NPlain 5 (QGet 3); NPlain 7 (QLoad 40 0);
            NPlain 10 (QConst 1); NPlain 12 (QBin 70); NPlain 13 (QBin 113)] in
  let c p := [NPlain 20 (QGet p); NPlain 22 (QConst 16); NCall 24 9 2 1] in
  guard_count 9 (q ++ [NIf 14 false false (c 3) []]) = (1%nat, 1%nat, 1%nat)
  /\ guard_count 9 (q ++ [NIf 14 false false (NPlain 16 (QGet 3) :: NPlain 17 (QConst 0) :: NPlain 18 (QStore 54 4) :: c 3) []])
     = (1%nat, 0%nat, 0%nat)
  /\ guard_count 9 (q ++ [NIf 14 false true [] (c 3)]) = (1%nat, 0%nat, 0%nat)
  /\ guard_count 9 (q ++ [NIf 14 false false (c 4) []]) = (1%nat, 1%nat, 0%nat)
  /\ guard_count 9 (q ++ [NIf 14 false false [NIf 15 false true [NPlain 16 (QConst 0); NPlain 17 (QConst 0); NPlain 18 (QStore 54 4)] (c 3)] []])
     = (1%nat, 1%nat, 1%nat)
  /\ guard_count 8 (q ++ [NIf 14 false false (c 3) []]) = (0%nat, 0%nat, 0%nat)
  /\ guards_of [(5, q ++ [NIf 14 false false (c 3) []]); (6, c 3)] [9] = [2; 1; 1]%nat.
Proof. repeat split; vm_compute; reflexivity. Qed.

Print Assumptions ex_guard.
