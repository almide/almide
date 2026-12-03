(* GuardPartModDiffB.v -- THE COMPARISON WITH AN ENGINE, IN A MEMORY THAT ENDS.

   GuardPartModDiff.v puts the module's own execution (`mfun`) against an
   engine. `mfun`'s memory is every address: where an engine trapped at an
   address out of bounds, `mfun` goes on, and that file's statements ask
   neither the function nor the reason of such a trap (`where_part`); a
   number the kernel computes beside them (`oob_fun`: the function of the
   first access past the end, of which nothing is proved) stood in.

   GuardPartBounded.v's `mfunb` is the same execution in a memory that ends:
   an access past the end traps. HERE the comparison's instruments are
   written over `mfunb`, in a memory of the pages the test's module has
   (`told * 65536` bytes, at every point: these are the tests whose memory
   may not grow):

     mfb            `mfunb` as a test runs it.
     run_steps_b,   GuardPartModDiff.v's `run_steps` and `mod_all` over it:
     mod_all_b      what the steps leave, folded to one number.
     where_deep_b   why there is no state, followed down the calls, and the
                    function whose own instruction has none. Reason 5 -- an
                    instruction that is not control and is NOT IN MEMORY (an
                    address out of bounds) -- is told from reason 1 (any
                    other instruction that is no call: `unreachable`).
     steps_where_b, the same of a list of steps, and of every case of a test.
     mod_where_b
     where_ok_b     what a test's statement asks: every case a state, an
                    `unreachable` or an address out of bounds; the step, the
                    function and the reason are the engine's -- OF EVERY
                    TRAP, those at an address out of bounds among them.

   AND one theorem that ties the two sides: a case the bounded steps end in a
   state, the unbounded steps end in the same (`run_steps_b_same`, by
   GuardPartBounded.v's `mfunb_same`).

   NOT SAID:
   - anything of a test whose memory GROWS (GuardPartModDiff.v's `run_gsteps`
     and the pages told there): the size here is one number.
   - that the size is the engine's. It is the pages of the test's module,
     which the statement's `mod_reads` reads of the module's bytes; that an
     engine gives a module the pages it declares is the engine's.
   - a STORE STEP of a case (four bytes written by the test's own exported
     function, not by a body of the shipped module) past the end: it ends the
     case with reason 5 and the function -2, which no engine's report is. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardWasmRefDiff GuardPartSegs GuardPartModDiff
  GuardPartBounded.
Import ListNotations.
Open Scope Z_scope.

(* The module's own execution in a memory of `lim` bytes, as a test runs it:
   no table, the environment `E` at every depth. *)
Definition mfb (E : orc) (trees : Z -> option (list node)) (lim : Z) (d fuel : nat) (path : list nat) (f : Z)
               (s0 : cst) : option (trace * outcome) :=
  mfunb uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) (fun _ _ => lim) d fuel path f s0.

(* ── the steps ── *)

Fixpoint run_steps_b (E : orc) (trees : Z -> option (list node)) (lim : Z) (d fuel : nat) (steps : list sstep)
                     (k : nat) (res : list Z) (m g : Z -> Z) : send :=
  match steps with
  | [] => SEnd res m g
  | SCall f args nres :: r =>
      match mfb E trees lim d fuel [] f (mkC (args_loc (map (sval res) args)) [] m g 0%nat) with
      | Some (_, OTrap) => STrap k
      | Some (_, OFuel) => SFuel k
      | Some (_, o) =>
          match end_state o with
          | Some sf => run_steps_b E trees lim d fuel r (S k) (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
          | None => SNone k
          end
      | None => SNone k
      end
  | SStore a off v :: r =>
      if u32 (sval res a) + off + 4 <=? lim
      then run_steps_b E trees lim d fuel r (S k) res (mstore m 4 (u32 (sval res a) + off) (sval res v)) g
      else STrap k
  | SGlo x v :: r => run_steps_b E trees lim d fuel r (S k) res m (set_glo g x (sval res v))
  end.

(* The memory is `pg` pages: what the environment answers, how far the bytes
   are folded, and where memory ends. *)
Definition mod_all_b (d fuel : nat) (pg : Z) (ng : nat) (wasm img : list Z) (glos : list (Z * Z))
                     (cases : list (list sstep)) : list (option Z) :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun steps => steps_sum pg ng (run_steps_b (pages pg) (tab T) (pg * 65536) d fuel steps 0%nat []
                                       (rbyte im) (rlook glos))) cases.

(* A case the bounded steps end in a state: the unbounded steps end in it. *)
Theorem run_steps_b_same : forall E trees lim d fuel steps k res m g res' m' g',
  run_steps_b E trees lim d fuel steps k res m g = SEnd res' m' g' ->
  run_steps E trees d fuel steps k res m g = SEnd res' m' g'.
Proof.
  intros E trees lim d fuel. induction steps as [|st r IH]; intros k res m g res' m' g'.
  - intros H. exact H.
  - destruct st as [f args nres | a off v | x v]; cbn [run_steps_b run_steps].
    + unfold mfb.
      destruct (mfunb uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) (fun _ _ => lim) d fuel [] f
                  (mkC (args_loc (map (sval res) args)) [] m g 0%nat)) as [[tb ob]|] eqn:Eb;
        [| intros H; discriminate H].
      destruct ob as [s' | l s' | s' | |]; try (intros H; discriminate H);
        rewrite (mfunb_same uo_real bo_real trees [] (fun _ => E) (fun _ _ => 0) (fun _ _ => lim) d fuel [] f _ _ _ Eb
                   ltac:(discriminate));
        cbn [end_state]; exact (IH _ _ _ _ _ _ _).
    + destruct (u32 (sval res a) + off + 4 <=? lim); [| intros H; discriminate H]. exact (IH _ _ _ _ _ _ _).
    + exact (IH _ _ _ _ _ _ _).
Qed.

(* ── why there is no state, and in which function ── *)

(* (0, -1): a state. (1, f): a trap at an instruction of `f`'s own that is no
   call and is in memory. (5, f): at an instruction of `f`'s own that is not
   control and is NOT in memory. (2, -1): out of fuel. (3, -1): no answer.
   (4, -1): a call that handed nothing back for another reason. *)
Fixpoint where_deep_b (E : orc) (trees : Z -> option (list node)) (lim : Z) (d fuel : nat) (path : list nat)
                      (f : Z) (s0 : cst) : Z * Z :=
  match d with
  | O => (3, -1)
  | S d' =>
      match mfb E trees lim (S d') fuel path f s0 with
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
                        let w := where_deep_b E trees lim d' fuel (cev y :: path) x (GuardPartModExec.frame np y) in
                        if fst w =? 0 then (4, -1) else w
                    | None => (4, -1)
                    end
                  else (4, -1)
              | None =>
                  match List.find (fun qi => Nat.eqb (fst qi) pos) (plains tree) with
                  | Some (_, i) => if in_mem lim i y then (1, f) else (5, f)
                  | None => (1, f)
                  end
              end
          | _, _ => (4, -1)
          end
      | Some _ => (0, -1)
      end
  end.

(* How a list of steps ends: (0, -1, -1) in a state; else the reason of the
   step that has none, that step's number, and the function. *)
Fixpoint steps_where_b (E : orc) (trees : Z -> option (list node)) (lim : Z) (d fuel : nat) (steps : list sstep)
                       (k : Z) (res : list Z) (m g : Z -> Z) : Z * Z * Z :=
  match steps with
  | [] => (0, -1, -1)
  | SCall f args nres :: r =>
      let s0 := mkC (args_loc (map (sval res) args)) [] m g 0%nat in
      match mfb E trees lim d fuel [] f s0 with
      | Some (_, o) =>
          match end_state o with
          | Some sf => steps_where_b E trees lim d fuel r (k + 1) (res ++ firstn nres (cstk sf)) (cmem sf) (cglo sf)
          | None => let w := where_deep_b E trees lim d fuel [] f s0 in (fst w, k, snd w)
          end
      | None => (3, k, -1)
      end
  | SStore a off v :: r =>
      if u32 (sval res a) + off + 4 <=? lim
      then steps_where_b E trees lim d fuel r (k + 1) res (mstore m 4 (u32 (sval res a) + off) (sval res v)) g
      else (5, k, -2)
  | SGlo x v :: r => steps_where_b E trees lim d fuel r (k + 1) res m (set_glo g x (sval res v))
  end.

Definition mod_where_b (told : Z) (d fuel : nat) (wasm img : list Z) (glos : list (Z * Z))
                       (cases : list (list sstep)) : list (Z * Z * Z) :=
  let T := module_trees wasm in
  let im := image_of img in
  map (fun steps => steps_where_b (pages told) (tab T) (told * 65536) d fuel steps 0 [] (rbyte im) (rlook glos))
      cases.

(* The engine's word for a reason: 1 `unreachable`, 2 an address out of
   bounds, -1 no trap. *)
Definition why_b (p : Z * Z * Z) : Z :=
  if fst (fst p) =? 1 then 1 else if fst (fst p) =? 5 then 2 else -1.

Definition clean_b (l : list (Z * Z * Z)) : bool :=
  forallb (fun p => (fst (fst p) =? 0) || (fst (fst p) =? 1) || (fst (fst p) =? 5)) l.

(* The functions are the engine's -- but where the step with no state is a
   STORE STEP of the case itself (-2: the test's own exported function, whose
   index is not this file's to know), no function is asked. *)
Fixpoint funs_ok_b (l : list (Z * Z * Z)) (efs : list Z) : bool :=
  match l, efs with
  | p :: l', e :: efs' => ((snd p =? -2) || (snd p =? e)) && funs_ok_b l' efs'
  | [], [] => true
  | _, _ => false
  end.

(* What a test's statement asks where every trap of the engine's was read of
   its own report: every case a state, a trap at an instruction that is no
   call, or an access past the end; the step it has no state at is the step
   the engine trapped at (`es`), the function is the function the engine
   stopped in (`efs`), and the reason is the engine's (`ews`). *)
Definition where_ok_b (l : list (Z * Z * Z)) (es efs ews : list Z) : bool :=
  clean_b l
  && list_eqb (map (fun p => snd (fst p)) l) es
  && funs_ok_b l efs
  && list_eqb (map why_b l) ews.

(* ... and where a trap's place was not read: the steps alone. *)
Definition steps_ok_b (l : list (Z * Z * Z)) (es : list Z) : bool :=
  clean_b l && list_eqb (map (fun p => snd (fst p)) l) es.

Definition count_where (w : Z) (l : list (Z * Z * Z)) : Z :=
  Z.of_nat (length (filter (fun p => fst (fst p) =? w) l)).

(* In how many cases the step, the function (a store step of the case itself
   apart) and the reason are not the engine's; and how many cases end at a
   store step of their own past the end (numbers beside the statement). *)
Definition where_differ_b (l : list (Z * Z * Z)) (es efs ews : list Z) : Z * Z * Z * Z :=
  (differ_z (map (fun p => snd (fst p)) l) es,
   differ_z (map (fun pe => if snd (fst pe) =? -2 then snd pe else snd (fst pe)) (combine l efs)) efs,
   differ_z (map why_b l) ews,
   Z.of_nat (length (filter (fun p => snd p =? -2) l))).

(* ── examples the kernel computes here ── *)

(* GuardPartModDiff.v's module of one function that stores a word at the
   address it is handed, one page: past the end from 65533 on -- reason 5, in
   function 0, at step 0 --, a state at 65532. The unbounded instrument says
   a state of both. And its module of one `unreachable`: reason 1. *)
Example ex_where_b :
  mod_where_b 1 4 100 ex_store_mod [] [] [[SCall 0 [AConst 65533] 0]; [SCall 0 [AConst 65532] 0]]
  = [(5, 0, 0); (0, -1, -1)]
  /\ mod_where 1 4 100 ex_store_mod [] [] [[SCall 0 [AConst 65533] 0]; [SCall 0 [AConst 65532] 0]]
     = [(0, -1, -1); (0, -1, -1)]
  /\ mod_where_b 1 4 100 ex_trap_mod [] [] [[SCall 0 [] 0]] = [(1, 0, 0)].
Proof. repeat split; vm_compute; reflexivity. Qed.

(* What the statement asks of them: the engine's step, function and reason
   (2: an address out of bounds) -- not another function, not `unreachable`. *)
Example ex_where_ok_b :
  where_ok_b [(5, 0, 0); (0, -1, -1)] [0; -1] [0; -1] [2; -1] = true
  /\ where_ok_b [(5, 0, 0); (0, -1, -1)] [0; -1] [3; -1] [2; -1] = false
  /\ where_ok_b [(5, 0, 0); (0, -1, -1)] [0; -1] [0; -1] [1; -1] = false
  /\ where_ok_b [(5, 0, 0); (0, -1, -1)] [1; -1] [0; -1] [2; -1] = false
  /\ where_ok_b [(2, 0, -1)] [0] [-1] [-1] = false
  /\ where_ok_b [(5, 1, -2)] [1] [9] [2] = true
  /\ where_ok_b [(5, 1, -2)] [1] [9] [1] = false
  /\ where_ok_b [(5, 0, 0)] [0] [0; 0] [2] = false
  /\ where_differ_b [(5, 0, 0); (0, -1, -1)] [0; -1] [3; -1] [1; -1] = (0, 1, 1, 0)
  /\ where_differ_b [(5, 1, -2)] [1] [9] [2] = (0, 0, 0, 1).
Proof. repeat split; vm_compute; reflexivity. Qed.

(* A store step of a case past the end: reason 5, the function -2. *)
Example ex_store_step_b :
  mod_where_b 1 4 100 ex_store_mod [] [] [[SStore (AConst 65533) 0 (AConst 7)]; [SStore (AConst 65532) 0 (AConst 7)]]
  = [(5, 0, -2); (0, -1, -1)].
Proof. vm_compute. reflexivity. Qed.

Print Assumptions run_steps_b_same.
Print Assumptions ex_where_b.
Print Assumptions ex_where_ok_b.
Print Assumptions ex_store_step_b.
