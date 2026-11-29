(* Almide trust spine — one execution in which a call of the allocator is a
   run of the allocator's tree.

   GuardPartsRun.v's `exec_p` is this spine's own account of a call. That an
   execution with a call of the allocator IS one, for some function, is shown
   here by computation: a function that asks for 20 bytes and drops what it
   is handed, the allocator being the body StructuralDecode.v lists.

     the caller    `i32.const 20; call 5; drop`
     the allocator GuardAllocRun.v's `alloc_probe_tree`, run from the
                   caller's memory with 20 in local 0, the heap's frontier
                   at 4096 and one page of memory: it makes no call, grows
                   no memory and enters no loop, and ends with 4096 on its
                   stack (GuardAllocRun.v's `a_bump_allocation_is_tame`).

   `an_execution_through_the_allocator`: the caller's run, its call left the
   memory and the value that run of the allocator ended with, is an `exec_p`
   for the byte 9000. One example; it shows the definition is not empty of
   executions that allocate, no more. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCompose GuardCalls GuardSet GuardComposeArgs GuardParts
  GuardFreeRun GuardFreeSet GuardAllocRun GuardPartsRun.
Import ListNotations.
Open Scope Z_scope.

Definition px_bo (_ _ _ : Z) : Z := 0.

(* Function 5 (the allocator) takes one value and leaves one. *)
Definition px_sig (x : Z) : option (nat * nat) := if x =? 5 then Some (1%nat, 1%nat) else None.

Definition px_caller_bytes : list Z := [ 65; 20; 16; 5; 26; 11 ].

Definition px_caller_tree : list node :=
  Eval vm_compute in
    match parse_body px_sig (fun _ => None) px_caller_bytes with Some t => t | None => [] end.

Example the_caller_is_read :
  parse_body px_sig (fun _ => None) px_caller_bytes = Some px_caller_tree
  /\ events px_caller_tree = [(2%nat, Some 5)]
  /\ aposs 5 px_caller_tree = [2%nat].
Proof. vm_compute. repeat split; reflexivity. Qed.

(* The functions accounted for: the caller, with no certificate (it writes
   nothing). *)
Definition px_parts (g : Z) : option (list node * list wcert) :=
  if g =? 2 then Some (px_caller_tree, []) else None.

(* The byte asked about. *)
Definition px_P (x : Z) : Prop := x = 9000.

Definition px_start : cst := mkC (fun _ => 0) [] (fun _ => 0) (fun _ => 0) 0%nat.

(* The state the allocator's run ends in. *)
Definition px_alloc_end : cst :=
  match snd ex_alloc_run with ONext s => s | _ => ex_alloc_state end.

Definition px_alloc_orc : orc := mkO (fun _ _ => 0) (fun _ _ => 0) (fun _ _ => 1).

(* What the caller's call leaves: the memory the allocator's run ended in,
   and the value on top of its stack. *)
Definition px_linked : orc := mkO (fun _ => cmem px_alloc_end) (fun _ _ => 0) (fun _ _ => 4096).

Definition px_run : trace * outcome := run ex_clz px_bo px_linked 10 px_caller_tree px_start.

(* (From GuardAllocRun.v's example, the state itself never written out: a
   state holds its memory as a function.) *)
Lemma the_allocators_run_ends :
  snd ex_alloc_run = ONext px_alloc_end /\ cstk px_alloc_end = [4096].
Proof.
  destruct a_bump_allocation_is_tame as [_ H]. unfold px_alloc_end.
  destruct (snd ex_alloc_run) as [s' | l s' | s' | |]; try contradiction.
  destruct H as [Hs _]. split; [reflexivity | exact Hs].
Qed.

(* The caller's three states: at its start, at the call (20 on the stack,
   the memory untouched), and after it (4096 on the stack, the allocator's
   memory). *)
Definition px_y1 : cst := mkC (fun _ => 0) [20] (fun _ => 0) (fun _ => 0) 0%nat.
Definition px_y2 : cst := mkC (fun _ => 0) [4096] (cmem px_alloc_end) (fun _ => 0) 1%nat.
Definition px_sf : cst := mkC (fun _ => 0) [] (cmem px_alloc_end) (fun _ => 0) 1%nat.

Example the_caller_goes_on_with_the_allocators_memory :
  px_run = ([(0%nat, px_start); (2%nat, px_y1); (4%nat, px_y2)], ONext px_sf).
Proof. lazy -[px_alloc_end]. reflexivity. Qed.

Lemma the_allocators_run_is_tame :
  forall q y, In (q, y) (fst ex_alloc_run) -> ~ In q (wild alloc_probe_tree).
Proof.
  intros q y Hy Hw.
  destruct a_bump_allocation_is_tame as [Ht _]. rewrite forallb_forall in Ht.
  specialize (Ht (q, y) Hy). cbn [fst] in Ht. apply negb_true_iff in Ht.
  assert (He : existsb (Nat.eqb q) (wild alloc_probe_tree) = true).
  { apply existsb_exists. exists q. split; [exact Hw | apply Nat.eqb_refl]. }
  rewrite He in Ht. discriminate Ht.
Qed.

Theorem an_execution_through_the_allocator :
  exec_p ex_clz px_bo 5 [] 99 alloc_probe_tree px_parts px_P 1 2 px_linked 10 px_start (fst px_run) (snd px_run).
Proof.
  pose proof the_caller_goes_on_with_the_allocators_memory as Er.
  destruct the_caller_is_read as (_ & Hev & Hap).
  cbn [exec_p]. exists px_caller_tree, []. split; [reflexivity |].
  split; [unfold px_run; apply surjective_pairing |].
  rewrite Er. cbn [fst].
  split; [| split; [| split]].
  - (* the block lies in the address space *)
    intros q y sz Hy Hq Hs. rewrite Hap in Hq. destruct Hq as [<- | []].
    destruct Hy as [Hy | [Hy | [Hy | []]]]; try discriminate Hy. injection Hy as <-.
    cbn [px_y1 cstk hd_error cev] in *. injection Hs as <-.
    change (oval px_linked 0%nat 0%nat) with 4096. vm_compute. discriminate.
  - (* the byte asked about is in no block handed out *)
    intros x Hx (q & y & sz & Hy & Hq & Hs & Hr). unfold px_P in Hx. subst x.
    rewrite Hap in Hq. destruct Hq as [<- | []].
    destruct Hy as [Hy | [Hy | [Hy | []]]]; try discriminate Hy. injection Hy as <-.
    cbn [px_y1 cstk hd_error cev] in *. injection Hs as <-.
    change (oval px_linked 0%nat 0%nat) with 4096 in Hr. vm_compute in Hr.
    destruct Hr as [_ Hr]. discriminate Hr.
  - intros c b [].
  - intros q e y He Hy. rewrite Hev in He. destruct He as [He | []]. injection He as <- <-.
    destruct Hy as [Hy | [Hy | [Hy | []]]]; try discriminate Hy. injection Hy as <-.
    right. left. split; [reflexivity |].
    exists px_alloc_orc, 600%nat, ex_alloc_state, (fst ex_alloc_run), (snd ex_alloc_run), px_alloc_end, 20.
    destruct the_allocators_run_ends as [Eo Est].
    (* the two runs are one term once the names are opened: nothing is computed *)
    split; [unfold ex_alloc_run, px_bo, px_alloc_orc; apply surjective_pairing |].
    split; [reflexivity |].
    split; [rewrite Eo; reflexivity |].
    split; [reflexivity |].
    split; [exact the_allocators_run_is_tame |].
    split; [reflexivity |].
    rewrite Est. reflexivity.
Qed.

Print Assumptions an_execution_through_the_allocator.
