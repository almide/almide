(* Almide trust spine — through the calls, a call of the free routine
   accounted for by the routine's own run.

   GuardParts.v's `set_keeps_parts` takes what a call of the free routine
   changes as a premise, as it takes the allocator's. Here that call is
   accounted for as a call of a member is: by a run of the routine's tree
   (GuardFreeRun.v's `free_tree`), entered with the memory the call was come
   to and ended in a state whose memory the caller goes on with.

     `exec_f`        GuardComposeArgs.v's `exec_a` with one more way to
                     account for a call: of function `fr`, a run of
                     `free_tree` that does not take the large free list's
                     path, the bytes asked about none of the four at
                     `block + 12` (`block`: what local 0 of that run held on
                     entry);
     `exec_f_keeps`  in such an execution the bytes asked about are, in every
                     state of the outermost run and at its end, what they
                     were -- GuardFreeRun.v's `free_keeps` at each call of
                     the routine, no premise about what it changes;
     `set_keeps_f`   the closed statement about a set of a module's
                     functions: function `fr` of the module has `free_tree`
                     for its tree (the kernel reads it off the module's
                     bytes), the heap starts at 100 or above, and the rest
                     as `set_keeps_a`.

   What it does NOT say. A call of the routine that takes the large free
   list's path is no part of an `exec_f`: of an execution with one, nothing
   is said here (GuardParts.v's statement, with its premise, still is).
   `exec_f` does not tie the run's local 0 to the operand its caller had on
   the stack, as `exec_a` does not for a member: which block each run of the
   routine was entered with is left to the reader, run by run. That the
   bytes asked about are not a freed block's first payload word is the
   reader's to establish -- a fact about which blocks are freed, no longer
   one about what the routine's code does. The allocator's contract stays a
   premise at each call of it, and so does a host function's. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCompose GuardCalls GuardSet GuardComposeArgs GuardParts
  GuardFreeRun.
Import ListNotations.
Open Scope Z_scope.

Section ExecFree.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable alloc : Z.

(* The functions whose calls are premises (the host's). *)
Variable prem : list Z.

(* The free routine. *)
Variable fr : Z.

Variable H0 : Z.
Variable parts : Z -> option (list node * list wcert).
Variable P : Z -> Prop.

Fixpoint exec_f (d : nat) (g : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome) : Prop :=
  match d with
  | 0%nat => False
  | S d' =>
      exists tree J,
        parts g = Some (tree, J)
        /\ run uo bo Or fuel tree s = (tr, o)
        /\ in_space Or alloc tree tr
        /\ (forall x, P x -> ~ in_fresh Or alloc tree tr x)
        /\ (forall c b, In c J -> snd c = Some b -> forall z, P z -> ~ held b s z)
        /\ (forall q e y, In (q, e) (events tree) -> In (q, y) tr ->
              match e with
              | None => False
              | Some x =>
                  ((x = alloc \/ In x prem) /\ forall z, P z -> omem Or (cev y) z = cmem y z)
                  \/ (x = fr
                      /\ exists O' fuel' s' tr' o' sf,
                           run uo bo O' fuel' free_tree s' = (tr', o')
                           /\ cmem s' = cmem y /\ outst o' sf /\ omem Or (cev y) = cmem sf
                           /\ (forall y', ~ In (free_large, y') tr')
                           /\ (forall z, P z ->
                                 ~ (u32 (cloc s' 0) + 12 <= z < u32 (cloc s' 0) + 16)))
                  \/ exists O' fuel' s' tr' o' sf,
                       exec_f d' x O' fuel' s' tr' o'
                       /\ cmem s' = cmem y /\ outst o' sf /\ omem Or (cev y) = cmem sf
              end)
  end.

Hypothesis Hjudged : forall g tree J, parts g = Some (tree, J) ->
  covered tree (map fst J) = true /\ Forall (judged_h alloc H0 tree) J /\ args_only tree J = true.

Hypothesis Hlow : forall x, P x -> H0 <= x.

(* The thirteen list heads end below the heap. *)
Hypothesis Hheap : 100 <= H0.

Theorem exec_f_keeps : forall d g Or fuel s tr o,
  exec_f d g Or fuel s tr o ->
  (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
  /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).
Proof.
  induction d as [|d IH]; intros g Or fuel s tr o He; cbn [exec_f] in He; [contradiction |].
  destruct He as (tree & J & Ht & Hr & Hsp & Hfr & Hheld & Hc).
  destruct (Hjudged g tree J Ht) as (Hcov & HJ & Ha).
  apply (writes_kept_args_calls alloc H0 tree J Hcov HJ Ha uo bo Or fuel s tr o P Hr);
    [| exact Hsp | exact Hfr | exact Hlow | exact Hheld].
  intros q e y Hev Hy x Hx. specialize (Hc q e y Hev Hy).
  destruct e as [c|]; [| contradiction].
  destruct Hc as [[_ Hal] | [(_ & O' & fuel' & s' & tr' & o' & sf & Hrun & Em & Hout & Eo & Hsm & Hfirst)
                           | (O' & fuel' & s' & tr' & o' & sf & Hex & Em & Hout & Eo)]].
  - exact (Hal x Hx).
  - destruct (free_keeps uo bo O' fuel' s' tr' o' P H0 Hrun Hsm Hheap Hlow Hfirst) as [_ Hend].
    rewrite Eo, (Hend sf Hout x Hx), Em. reflexivity.
  - destruct (IH c O' fuel' s' tr' o' Hex) as [_ Hend].
    rewrite Eo, (Hend sf Hout x Hx), Em. reflexivity.
Qed.

End ExecFree.

Print Assumptions exec_f_keeps.

(* ══ A SET OF A MODULE'S FUNCTIONS ═════════════════════════════════════ *)

(* Function `fr` of the module is the free routine: the tree the kernel reads
   for it off the module's bytes is `free_tree`. *)
Definition free_shipped (wasm : list Z) (fr : Z) : Prop := module_tree wasm fr = Some free_tree.

(* `T`: the functions of whose calls the statement still takes a premise --
   imports of the module, each (GuardParts.v's `is_import`). The free routine
   is not among them. *)
Definition set_keeps_f (wasm : list Z) (alloc fr : Z) (T : list Z) (S : list (Z * list wcert)) : Prop :=
  one_memory wasm = true
  /\ free_shipped wasm fr
  /\ Forall (fun x => is_import wasm x = true) T
  /\ exists H0, module_heap wasm alloc H0
  /\ 100 <= H0
  /\ set_closed_a wasm alloc (fr :: T) S
  /\ forall uo bo (P : Z -> Prop),
       (forall x, P x -> H0 <= x) ->
       forall d g Or fuel s tr o,
         exec_f uo bo alloc T fr (set_parts wasm S) P d g Or fuel s tr o ->
         (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
         /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem set_keeps_f_intro : forall wasm alloc fr H0 T S,
  one_memory wasm = true ->
  free_shipped wasm fr ->
  Forall (fun x => is_import wasm x = true) T ->
  module_heap wasm alloc H0 ->
  100 <= H0 ->
  set_closed_a wasm alloc (fr :: T) S ->
  set_judged_a wasm alloc H0 S ->
  set_keeps_f wasm alloc fr T S.
Proof.
  intros wasm alloc fr H0 T S H1 Hf HT Hh H100 Hc HJ.
  split; [exact H1 |]. split; [exact Hf |]. split; [exact HT |]. exists H0.
  split; [exact Hh |]. split; [exact H100 |]. split; [exact Hc |].
  intros uo bo P Hlow d g Or fuel s tr o He.
  apply (exec_f_keeps uo bo alloc T fr H0 (set_parts wasm S) P) with (d := d) (g := g) (Or := Or) (fuel := fuel);
    [| exact Hlow | exact H100 | exact He].
  intros g' tree J Hp. unfold set_parts in Hp.
  destruct (certs_of S g') as [J'|] eqn:Ec; [| discriminate Hp].
  destruct (module_tree wasm g') as [tree'|] eqn:Et; [| discriminate Hp].
  injection Hp as <- <-.
  unfold set_judged_a in HJ. rewrite Forall_forall in HJ.
  destruct (HJ (g', J') (certs_of_in S g' J' Ec)) as (tree2 & Ht2 & Hcov & Hj & Ha). cbn [fst snd] in *.
  rewrite Et in Ht2. injection Ht2 as <-.
  split; [exact Hcov |]. split; [exact Hj | exact Ha].
Qed.

Print Assumptions set_keeps_f_intro.
