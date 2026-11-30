(* Almide trust spine — the two premises about a frame's callees, checked on
   the bodies of a module's functions.

   GuardCalleeExec.v removes the premises of GuardCalleeFirst.v and
   GuardGlobalLocal.v in an execution through the calls (`exec_r`), given
   facts about the functions accounted for. Here those facts are
   computations the kernel runs on a list of bodies:

     `tree_at fns`     the functions accounted for: the tree the kernel
                       reads for the body listed first under an index.

     `firsts_ok`       every function of `D` has an index of its own (not a
                       call through the table) and a listed body whose tree
                       GuardReturnsFirst.v's `returns_first_ok` accepts.

     `closed_trees`    every listed function is in `reb`, or the kernel
                       reads a tree for its body that assigns `g` nowhere
                       and calls no function of `reb` (and nothing through
                       the table when `ind`); and the table holds a function
                       of `reb` only when `ind`.

     `frame_first_exec`   then an execution through the calls of a listed
                          function is a run of its tree with the calls of
                          the functions in `D` read as leaving their first
                          operand.

     `frame_global_exec`  then an execution through the calls of a listed
                          function none of whose own calls may assign `g`
                          goes as the run of its tree with `g` read as a
                          local no instruction of it names.

   So what a rule says of every run of the rewritten tree it says of every
   such execution of the function, with no premise left about what the
   calls answered.

   What it does NOT say. `exec_r` is GuardCalleeExec.v's own account of a
   call (its header lists what an execution leaves out and what it takes of
   an import). That `fns` are the bodies a module has under those indices,
   and `tbl` what its element segments hold, is not said here. The
   reference run is this development's own definition. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec.
Import ListNotations.
Open Scope Z_scope.

Section Bodies.

(* The sections the kernel makes the table of signatures from. *)
Variable types imps funcs : list Z.

Fixpoint tree_at (fns : list (Z * list Z)) (x : Z) : option (list node) :=
  match fns with
  | [] => None
  | (y, b) :: r => if y =? x then tree_of types imps funcs b else tree_at r x
  end.

Definition firsts_ok (D : list Z) (fns : list (Z * list Z)) : bool :=
  forallb (fun x => (0 <=? x)
                    && match tree_at fns x with
                       | Some t => returns_first_ok t
                       | None => false
                       end) D.

Lemma firsts_ok_sound : forall D fns,
  firsts_ok D fns = true ->
  forall x, In x D -> 0 <= x /\ exists t, tree_at fns x = Some t /\ returns_first_ok t = true.
Proof.
  intros D fns H x Hx. unfold firsts_ok in H. rewrite forallb_forall in H. specialize (H x Hx).
  apply andb_prop in H. destruct H as [H0 Ht]. apply Z.leb_le in H0. split; [exact H0 |].
  destruct (tree_at fns x) as [t|]; [| discriminate Ht]. exists t. split; [reflexivity | exact Ht].
Qed.

Definition listed (reb : list Z) (x : Z) : bool := existsb (Z.eqb x) reb.

Definition closed_trees (g : Z) (reb : list Z) (ind : bool) (tbl : list Z) (fns : list (Z * list Z)) : bool :=
  (ind || negb (existsb (listed reb) tbl))
  && forallb (fun fb => listed reb (fst fb)
                        || match tree_of types imps funcs (snd fb) with
                           | Some t => quiet_tree g reb ind t
                           | None => false
                           end) fns.

Lemma listed_in : forall reb x, listed reb x = true -> In x reb.
Proof.
  intros reb x H. unfold listed in H. apply existsb_exists in H. destruct H as (y & Hy & He).
  apply Z.eqb_eq in He. subst y. exact Hy.
Qed.

Lemma closed_trees_fns : forall g reb ind tbl fns,
  closed_trees g reb ind tbl fns = true ->
  forall x t, tree_at fns x = Some t -> In x reb \/ quiet_tree g reb ind t = true.
Proof.
  intros g reb ind tbl fns H. unfold closed_trees in H. apply andb_prop in H. destruct H as [_ H].
  induction fns as [|[y b] r IH]; intros x t Ht; cbn [tree_at] in Ht; [discriminate Ht |].
  cbn [forallb fst snd] in H. apply andb_prop in H. destruct H as [Hy Hr].
  destruct (y =? x) eqn:E.
  - apply Z.eqb_eq in E. subst y. apply orb_prop in Hy. destruct Hy as [Hl | Hq].
    + left. exact (listed_in reb x Hl).
    + right. rewrite Ht in Hq. exact Hq.
  - exact (IH Hr x t Ht).
Qed.

Lemma closed_trees_tbl : forall g reb ind tbl fns,
  closed_trees g reb ind tbl fns = true ->
  ind = false -> forall t, In t tbl -> ~ In t reb.
Proof.
  intros g reb ind tbl fns H Hi t Ht. unfold closed_trees in H. apply andb_prop in H. destruct H as [H _].
  subst ind. cbn [orb] in H. apply negb_true_iff in H.
  apply (not_listed reb t).
  destruct (existsb (Z.eqb t) reb) eqn:E; [| reflexivity].
  assert (Hx : existsb (listed reb) tbl = true).
  { apply existsb_exists. exists t. split; [exact Ht | exact E]. }
  rewrite Hx in H. discriminate H.
Qed.

(* An execution through the calls of a listed function is a run of its tree
   with the calls of the functions in `D` read as leaving their first
   operand. *)
Theorem frame_first_exec : forall uo bo D fns tbl d f Or fuel s tr o tree,
  firsts_ok D fns = true ->
  tree_at fns f = Some tree ->
  exec_r uo bo (tree_at fns) tbl d f Or fuel s tr o ->
  run uo bo Or fuel (tfirst D tree) s = (tr, o).
Proof.
  intros uo bo D fns tbl d f Or fuel s tr o tree Hok Ht H.
  exact (first_exec_run uo bo (tree_at fns) tbl D d f Or fuel s tr o tree H Ht (firsts_ok_sound D fns Hok)).
Qed.

(* An execution through the calls of a listed function none of whose own
   calls may assign `g` goes as the run of its tree with `g` read as a local
   no instruction of it names. *)
Theorem frame_global_exec : forall uo bo g reb ind fns tbl L d f Or fuel s tr o tree,
  closed_trees g reb ind tbl fns = true ->
  tree_at fns f = Some tree ->
  no_rebind_call reb ind tree = true ->
  fresh L tree = true ->
  exec_r uo bo (tree_at fns) tbl d f Or fuel s tr o ->
  exists tr' o',
    run uo bo Or fuel (tglob g L tree) (with_local g L s) = (tr', o') /\ trel g L tr tr' /\ orel g L o o'.
Proof.
  intros uo bo g reb ind fns tbl L d f Or fuel s tr o tree Hc Ht Hq Hf H.
  exact (global_exec_run uo bo (tree_at fns) tbl g reb ind
           (closed_trees_fns g reb ind tbl fns Hc) (closed_trees_tbl g reb ind tbl fns Hc)
           L d f Or fuel s tr o tree H Ht Hq Hf).
Qed.

End Bodies.

Print Assumptions frame_first_exec.
Print Assumptions frame_global_exec.

(* ══ EXAMPLES ══════════════════════════════════════════════════════════ *)

(* Three functions over the type `(i32) -> i32` (type 0) and `() -> ()`
   (type 1), global 0 the one asked about:
     function 0: `local.get 0`                       hands back its parameter
     function 1: `i32.const 7 ; global.set 0`        assigns the global
     function 2: `local.get 0 ; call 0 ; drop`       calls function 0 only *)
Definition ex_types : list Z := [ 2; 96; 1; 127; 1; 127; 96; 0; 0 ].
Definition ex_funcs : list Z := [ 3; 0; 1; 0 ].
Definition ex_fns : list (Z * list Z) :=
  [ (0, [ 32; 0; 11 ]); (1, [ 65; 7; 36; 0; 11 ]); (2, [ 32; 0; 16; 0; 26; 32; 0; 11 ]) ].

Example ex_firsts : firsts_ok ex_types [0] ex_funcs [0] ex_fns = true.
Proof. vm_compute. reflexivity. Qed.

(* Function 1 does not hand back its parameter. *)
Example ex_firsts_no : firsts_ok ex_types [0] ex_funcs [1] ex_fns = false.
Proof. vm_compute. reflexivity. Qed.

(* Only function 1 may assign global 0: the list is closed. *)
Example ex_closed : closed_trees ex_types [0] ex_funcs 0 [1] false [] ex_fns = true.
Proof. vm_compute. reflexivity. Qed.

(* With function 1 left out of the list it is not. *)
Example ex_closed_no : closed_trees ex_types [0] ex_funcs 0 [] false [] ex_fns = false.
Proof. vm_compute. reflexivity. Qed.

(* A table that holds function 1 while `ind` is false: not closed. *)
Example ex_closed_tbl : closed_trees ex_types [0] ex_funcs 0 [1] false [1] ex_fns = false.
Proof. vm_compute. reflexivity. Qed.
