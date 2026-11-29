(* Almide trust spine — through the calls, with callees that write the
   twelve bytes at an address they were handed.

   GuardCompose.v's `exec_keeps` and GuardSet.v's `set_keeps` are about
   functions that write only blocks their own calls of the allocator
   returned (and below the heap). A function that calls `$inc` -- which adds
   one to the count in the first word of the block it is handed -- is not in
   any such set: its callee's theorem names a local (`function_keeps_args`).

   Here a set may hold those too. Each member comes with the certificates of
   its writes (`wcert`: a write, the access it is, and for a write into the
   twelve bytes at what a local holds, that local, one the tree never
   assigns). An execution through the calls (`exec_a`) is GuardCompose.v's
   with one clause more, said of EVERY activation in it: the bytes asked
   about are not among the twelve at an address a named local of that
   activation held when it was entered.

     `exec_a_keeps`   in such an execution the bytes asked about are, in
                      every state of the outermost run and at its end, what
                      they were;
     `set_keeps_a`    the closed statement about a set of a module's
                      functions with their certificates. Its list `T` names
                      functions that are no members and of whose calls the
                      statement takes the premise it takes of the
                      allocator's (they leave the bytes asked about as they
                      found them): `[]` for none, or the parts GuardParts.v
                      names.

   So: executed through all its calls, a member changes no byte at or above
   the heap's start but in a block one of the activations was handed by the
   allocator, or among the twelve bytes at an address SOME activation was
   entered with in a local its certificates name.

   What it does NOT say. `exec_a` does not tie an activation's locals to the
   operands its caller had on the stack: which addresses the callees are
   entered with is left to the reader of the theorem, activation by
   activation (with the caller's operands for them, the clause is about the
   values passed). Nothing says a named local holds a block. And as in
   GuardCompose.v: `exec_a` is this file's own account of a call, an
   execution in which a call does not return is not one, and the allocator's
   contract is a premise at each call of it. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCompose GuardCalls GuardSet.
Import ListNotations.
Open Scope Z_scope.

Section ExecArgs.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable alloc : Z.

(* The functions whose calls are premises, as the allocator's are: a call of
   one leaves the bytes asked about as it found them. Empty, or the parts
   GuardParts.v names (the host's functions, the proven free routine). *)
Variable prem : list Z.

Variable H0 : Z.

(* The functions accounted for: each with its tree and the certificates of
   its writes. *)
Variable parts : Z -> option (list node * list wcert).

(* The bytes asked about. *)
Variable P : Z -> Prop.

Fixpoint exec_a (d : nat) (g : Z) (Or : orc) (fuel : nat) (s : cst) (tr : trace) (o : outcome) : Prop :=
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
                  \/ exists O' fuel' s' tr' o' sf,
                       exec_a d' x O' fuel' s' tr' o'
                       /\ cmem s' = cmem y /\ outst o' sf /\ omem Or (cev y) = cmem sf
              end)
  end.

(* Every function accounted for: its certificates name all its writing
   instructions, each is judged, and every local named is one its tree never
   assigns. *)
Hypothesis Hjudged : forall g tree J, parts g = Some (tree, J) ->
  covered tree (map fst J) = true /\ Forall (judged_h alloc H0 tree) J /\ args_only tree J = true.

Hypothesis Hlow : forall x, P x -> H0 <= x.

Theorem exec_a_keeps : forall d g Or fuel s tr o,
  exec_a d g Or fuel s tr o ->
  (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
  /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).
Proof.
  induction d as [|d IH]; intros g Or fuel s tr o He; cbn [exec_a] in He; [contradiction |].
  destruct He as (tree & J & Ht & Hr & Hsp & Hfr & Hheld & Hc).
  destruct (Hjudged g tree J Ht) as (Hcov & HJ & Ha).
  apply (writes_kept_args_calls alloc H0 tree J Hcov HJ Ha uo bo Or fuel s tr o P Hr);
    [| exact Hsp | exact Hfr | exact Hlow | exact Hheld].
  intros q e y Hev Hy x Hx. specialize (Hc q e y Hev Hy).
  destruct e as [c|]; [| contradiction].
  destruct Hc as [[_ Hal] | (O' & fuel' & s' & tr' & o' & sf & Hex & Em & Hout & Eo)].
  - exact (Hal x Hx).
  - destruct (IH c O' fuel' s' tr' o' Hex) as [_ Hend].
    rewrite Eo, (Hend sf Hout x Hx), Em. reflexivity.
Qed.

End ExecArgs.

Print Assumptions exec_a_keeps.

(* ══ A FUNCTION OF A MODULE, WITH ITS CERTIFICATES ═════════════════════ *)

(* What is computed and proved of one function: the kernel reads its tree
   from the module's bytes, the certificates name every writing instruction
   of it, each write is judged, and every local named is never assigned. *)
Definition function_judged_a (wasm : list Z) (g alloc H0 : Z) (J : list wcert) : Prop :=
  exists tree, module_tree wasm g = Some tree
    /\ covered tree (map fst J) = true
    /\ Forall (judged_h alloc H0 tree) J
    /\ args_only tree J = true.

Theorem judged_a_keeps : forall wasm f alloc H0 J,
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  function_judged_a wasm f alloc H0 J ->
  function_keeps_args_through wasm f alloc J.
Proof.
  intros wasm f alloc H0 J H1 Hh (tree & Ht & Hc & HJ & Ha).
  split; [exact H1 |]. exists H0. split; [exact Hh |]. exists tree. split; [exact Ht |].
  split; [exact (writes_kept_args_calls alloc H0 tree J Hc HJ Ha)
         | exact (writes_kept_args_upto alloc H0 tree J Hc HJ Ha)].
Qed.

(* A function no write of which needs a local named is one of these, its
   certificates naming none. *)
Definition plain_certs (J0 : list (nat * fin)) : list wcert :=
  map (fun c => (c, @None hbase)) J0.

Lemma plain_certs_fst : forall J0, map fst (plain_certs J0) = J0.
Proof.
  induction J0 as [|c r IH]; [reflexivity |]. cbn [plain_certs map fst]. f_equal. exact IH.
Qed.

Lemma plain_certs_args : forall tree J0, args_only tree (plain_certs J0) = true.
Proof.
  intros tree J0. unfold args_only. apply forallb_forall. intros c Hc.
  unfold plain_certs in Hc. apply in_map_iff in Hc. destruct Hc as (c0 & <- & _). reflexivity.
Qed.

Lemma plain_certs_judged : forall alloc H0 tree J0,
  Forall (judged alloc H0 tree) J0 -> Forall (judged_h alloc H0 tree) (plain_certs J0).
Proof.
  intros alloc H0 tree J0 H. induction H as [|c r Hc _ IH]; [constructor |].
  cbn [plain_certs map]. constructor; [| exact IH].
  destruct c as [p fi]. exact (judged_plain alloc H0 tree p fi Hc).
Qed.

Theorem judged_a_of_pure : forall wasm g alloc H0 tree J0,
  module_tree wasm g = Some tree ->
  covered tree J0 = true ->
  Forall (judged alloc H0 tree) J0 ->
  function_judged_a wasm g alloc H0 (plain_certs J0).
Proof.
  intros wasm g alloc H0 tree J0 Ht Hc HJ. exists tree. split; [exact Ht |].
  split; [rewrite plain_certs_fst; exact Hc |].
  split; [exact (plain_certs_judged alloc H0 tree J0 HJ) | exact (plain_certs_args tree J0)].
Qed.

(* ══ A SET OF A MODULE'S FUNCTIONS, WITH THEIR CERTIFICATES ════════════ *)

Fixpoint certs_of (S : list (Z * list wcert)) (g : Z) : option (list wcert) :=
  match S with
  | [] => None
  | (g', J) :: r => if g =? g' then Some J else certs_of r g
  end.

Lemma certs_of_in : forall S g J, certs_of S g = Some J -> In (g, J) S.
Proof.
  induction S as [|[g' J'] r IH]; intros g J H; cbn [certs_of] in H; [discriminate H |].
  destruct (g =? g') eqn:E.
  - apply Z.eqb_eq in E. subst g'. injection H as <-. left. reflexivity.
  - right. exact (IH g J H).
Qed.

(* The members' trees, as the kernel reads them, each with its certificates. *)
Definition set_parts (wasm : list Z) (S : list (Z * list wcert)) (g : Z)
  : option (list node * list wcert) :=
  match certs_of S g with
  | Some J => match module_tree wasm g with
              | Some tree => Some (tree, J)
              | None => None
              end
  | None => None
  end.

Definition set_judged_a (wasm : list Z) (alloc H0 : Z) (S : list (Z * list wcert)) : Prop :=
  Forall (fun e => function_judged_a wasm (fst e) alloc H0 (snd e)) S.

(* Every call a member's tree has is of the allocator, of a function in `T`
   (a premise at each call), or of a member. *)
Definition set_closed_a (wasm : list Z) (alloc : Z) (T : list Z) (S : list (Z * list wcert)) : Prop :=
  closed_in wasm alloc (T ++ map fst S) (map fst S).

Definition set_keeps_a (wasm : list Z) (alloc : Z) (T : list Z) (S : list (Z * list wcert)) : Prop :=
  one_memory wasm = true
  /\ exists H0, module_heap wasm alloc H0
  /\ set_closed_a wasm alloc T S
  /\ forall uo bo (P : Z -> Prop),
       (forall x, P x -> H0 <= x) ->
       forall d g Or fuel s tr o,
         exec_a uo bo alloc T (set_parts wasm S) P d g Or fuel s tr o ->
         (forall q y, In (q, y) tr -> forall x, P x -> cmem y x = cmem s x)
         /\ (forall s', outst o s' -> forall x, P x -> cmem s' x = cmem s x).

Theorem set_keeps_a_intro : forall wasm alloc H0 T S,
  one_memory wasm = true ->
  module_heap wasm alloc H0 ->
  set_closed_a wasm alloc T S ->
  set_judged_a wasm alloc H0 S ->
  set_keeps_a wasm alloc T S.
Proof.
  intros wasm alloc H0 T S H1 Hh Hc HJ.
  split; [exact H1 |]. exists H0. split; [exact Hh |]. split; [exact Hc |].
  intros uo bo P Hlow d g Or fuel s tr o He.
  apply (exec_a_keeps uo bo alloc T H0 (set_parts wasm S) P) with (d := d) (g := g) (Or := Or) (fuel := fuel);
    [| exact Hlow | exact He].
  intros g' tree J Hp. unfold set_parts in Hp.
  destruct (certs_of S g') as [J'|] eqn:Ec; [| discriminate Hp].
  destruct (module_tree wasm g') as [tree'|] eqn:Et; [| discriminate Hp].
  injection Hp as <- <-.
  unfold set_judged_a in HJ. rewrite Forall_forall in HJ.
  destruct (HJ (g', J') (certs_of_in S g' J' Ec)) as (tree2 & Ht2 & Hcov & Hj & Ha). cbn [fst snd] in *.
  rewrite Et in Ht2. injection Ht2 as <-.
  split; [exact Hcov |]. split; [exact Hj | exact Ha].
Qed.

Print Assumptions set_keeps_a_intro.
