(* ═══ An execution through a call, worked in the kernel ══════════════════
 *
 * GuardCompose.v's `exec` says what an execution of a function is when the
 * functions it calls are accounted for by executions of their own. Its
 * theorem (`exec_keeps`) is about every such execution. This file shows one:
 * a function that calls another, the callee writing memory, put together the
 * way a module runs them -- the callee entered with the caller's memory and
 * the argument the caller pushed, the caller going on with the memory the
 * callee ended in.
 *
 *   function 1, (i32) -> ():   local.get 0 ; i32.const 7 ; i32.store ; end
 *   function 2, () -> ():      i32.const 100 ; call 1 ; end
 *
 * Function 2 run from an empty memory ends with 7 in the word at 100: the
 * store is the callee's, and the caller's run has it only through the
 * memory its call is said to leave, which here is the memory the callee's
 * own run ended in. The byte asked about (5000) is one neither writes.
 *
 * Nothing here is a statement about every module: it is one instance, so
 * that `exec` is seen to hold of a run with a call in it, and how. The same
 * two bodies are run by an engine as one module, and the memory it leaves
 * compared with the memory of the run here
 * (scripts/probe-path-rule/exec_example.py).
 *)
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmFrame
  GuardPathAdequate GuardWrites GuardCompose.
From Stdlib Require Import ZArith List Lia.
Import ListNotations.
Open Scope Z_scope.

Definition ex_uo (_ _ : Z) : Z := 0.
Definition ex_bo (_ _ _ : Z) : Z := 0.

(* What a call takes and leaves: function 1 takes one value and leaves none. *)
Definition ex_sig (x : Z) : option (nat * nat) := if x =? 1 then Some (1%nat, 0%nat) else None.

Definition callee_bytes : list Z := [ 32; 0; 65; 7; 54; 2; 0; 11 ].
Definition caller_bytes : list Z := [ 65; 228; 0; 16; 1; 11 ].

Definition tree_or (b : list Z) : list node :=
  match parse_body ex_sig (fun _ => None) b with Some t => t | None => [] end.

Definition callee_tree : list node := tree_or callee_bytes.
Definition caller_tree : list node := tree_or caller_bytes.

Example the_two_bodies_are_read :
  parse_body ex_sig (fun _ => None) callee_bytes = Some callee_tree
  /\ parse_body ex_sig (fun _ => None) caller_bytes = Some caller_tree
  /\ poss caller_tree = [0%nat; 3%nat]
  /\ events caller_tree = [(3%nat, Some 1)]
  /\ events callee_tree = [].
Proof. vm_compute. repeat split; reflexivity. Qed.

(* The functions accounted for. No function is the allocator here (9 is no
   function of the two). *)
Definition ex_trees (g : Z) : option (list node) :=
  if g =? 1 then Some callee_tree else if g =? 2 then Some caller_tree else None.

Definition ex_alloc : Z := 9.

(* The byte asked about. *)
Definition ex_P (x : Z) : Prop := x = 5000.

(* The caller starts in an empty memory. *)
Definition zero_mem (_ : Z) : Z := 0.
Definition caller_start : cst := mkC (fun _ => 0) [] zero_mem (fun _ => 0) 0%nat.

(* The callee is entered with the caller's memory at the call and, in local
   0, the argument the caller pushed. *)
Definition callee_start : cst := mkC (fun x => if x =? 0 then 100 else 0) [] zero_mem (fun _ => 0) 0%nat.

Definition any_orc : orc := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 0).

Definition callee_run : trace * outcome := run ex_uo ex_bo any_orc 10 callee_tree callee_start.

Definition callee_end : cst :=
  match snd callee_run with ONext s => s | _ => callee_start end.

(* What the caller's call leaves: the memory the callee's run ended in. *)
Definition linked : orc := mkO (fun _ => cmem callee_end) (fun _ _ => 0) (fun _ _ => 0).

Definition caller_run : trace * outcome := run ex_uo ex_bo linked 10 caller_tree caller_start.

(* The callee's own run ends in a state, with 7 in the word at 100. *)
Example the_callee_stores :
  snd callee_run = ONext callee_end
  /\ mload (cmem callee_end) 40 100 = 7.
Proof. vm_compute. split; reflexivity. Qed.

(* The caller's run: two events, the second at the call, come to with the
   argument on the stack and the memory still empty; it ends in a state whose
   memory is the callee's. *)
Example the_caller_goes_on_with_the_callees_memory :
  exists y sf,
    caller_run = ([(0%nat, caller_start); (3%nat, y)], ONext sf)
    /\ cstk y = [100] /\ cmem y = zero_mem /\ cev y = 0%nat
    /\ cmem sf = cmem callee_end
    /\ mload (cmem sf) 40 100 = 7.
Proof.
  eexists. eexists. split; [vm_compute; reflexivity |].
  repeat split; reflexivity.
Qed.

(* An execution of the callee, no call deep. *)
Lemma callee_exec :
  exec ex_uo ex_bo ex_alloc ex_trees ex_P 1 1 any_orc 10 callee_start (fst callee_run) (snd callee_run).
Proof.
  cbn [exec]. exists callee_tree. split; [reflexivity |].
  split; [apply surjective_pairing |].
  split; [| split].
  - intros q y sz _ Hq. vm_compute in Hq. contradiction.
  - intros x _ (q & y & sz & _ & Hq & _). vm_compute in Hq. contradiction.
  - intros q e y He. vm_compute in He. contradiction.
Qed.

(* The execution of the caller, one call deep: its call is accounted for by
   the callee's execution above, entered with the memory the call was come to
   in and ended in the state whose memory the caller goes on with. *)
Theorem an_execution_through_a_call :
  exec ex_uo ex_bo ex_alloc ex_trees ex_P 2 2 linked 10 caller_start (fst caller_run) (snd caller_run).
Proof.
  cbn [exec]. exists caller_tree. split; [reflexivity |].
  split; [apply surjective_pairing |].
  split; [| split].
  - intros q y sz _ Hq. vm_compute in Hq. contradiction.
  - intros x _ (q & y & sz & _ & Hq & _). vm_compute in Hq. contradiction.
  - intros q e y He Hy.
    assert (Hev : events caller_tree = [(3%nat, Some 1)]) by (vm_compute; reflexivity).
    rewrite Hev in He. destruct He as [He | []]. injection He as <- <-.
    destruct the_caller_goes_on_with_the_callees_memory as (y0 & sf & Er & _ & Em & Ee & _).
    rewrite Er in Hy. cbn [fst] in Hy.
    destruct Hy as [Hy | [Hy | []]]; [discriminate Hy |]. injection Hy as <-.
    right. exists any_orc, 10%nat, callee_start, (fst callee_run), (snd callee_run), callee_end.
    split; [exact callee_exec |].
    split; [rewrite Em; reflexivity |].
    split.
    + destruct the_callee_stores as [Eo _]. rewrite Eo. reflexivity.
    + rewrite Ee. reflexivity.
Qed.

Print Assumptions an_execution_through_a_call.

(* The run has the byte asked about as it was: read off the run. This is
   not `exec_keeps` applied: that theorem needs every write of the functions
   accounted for judged, and this callee stores where its argument says,
   which no rule judges. The example is of `exec`, not of the theorem. *)
Example the_byte_asked_about_stays :
  forall q y, In (q, y) (fst caller_run) -> cmem y 5000 = 0.
Proof.
  destruct the_caller_goes_on_with_the_callees_memory as (y0 & sf & Er & _ & Em & _).
  intros q y Hy. rewrite Er in Hy. cbn [fst] in Hy.
  destruct Hy as [Hy | [Hy | []]]; injection Hy as _ <-; [reflexivity | rewrite Em; reflexivity].
Qed.
