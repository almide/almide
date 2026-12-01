(* Almide trust spine — a routine's tree, up to where its instructions start.

   The tree GuardFunction.v's `module_tree` reads from a module holds, with
   each instruction, the byte it starts at. A call's function index takes one
   byte below 128 and two from there on: the same routine, calling functions
   whose indices are large, is the same instructions at LATER bytes. The
   theorems of the routine files are about one tree, its bytes those of the
   small indices.

   The reference run uses the byte an instruction starts at for one thing
   only: it is what an event of the trace is labelled with.

     run_repos     the tree with every start byte `p` replaced by `rho p`
                   runs as the tree does: the same outcome, and the same
                   trace with each event's label `p` replaced by `rho p`.
     exec_r_repos  so an execution that follows its calls (GuardCalleeExec.v's
                   `exec_r`), of a function whose tree is `repos rho T0`, is
                   a run of `T0` in which every call of `T0` come to is
                   followed the same way.
     same_upto     the kernel's check: the module's tree for a function is
                   `T0` with its start bytes replaced by the function's own
                   (the two lists of start bytes paired in order) -- compared
                   instruction by instruction, so that `true` means the
                   tree IS `repos rho T0` for the `rho` the check made.

   Nothing is assumed of `rho`. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint.
Import ListNotations.
Open Scope Z_scope.

Fixpoint repos1 (rho : nat -> nat) (n : node) : node :=
  match n with
  | NPlain p i => NPlain (rho p) i
  | NBlock p res body => NBlock (rho p) res (map (repos1 rho) body)
  | NLoop p res body => NLoop (rho p) res (map (repos1 rho) body)
  | NIf p res he thn els => NIf (rho p) res he (map (repos1 rho) thn) (map (repos1 rho) els)
  | NBr p l => NBr (rho p) l
  | NBrIf p l => NBrIf (rho p) l
  | NBrTable p ls d => NBrTable (rho p) ls d
  | NReturn p => NReturn (rho p)
  | NUnreachable p => NUnreachable (rho p)
  | NCall p x np nr => NCall (rho p) x np nr
  | NOther p np nr wm => NOther (rho p) np nr wm
  end.

Definition repos (rho : nat -> nat) (ns : list node) : list node := map (repos1 rho) ns.

(* An event, and a call of a tree, with the label replaced. *)
Definition rl (rho : nat -> nat) (e : nat * cst) : nat * cst := (rho (fst e), snd e).
Definition rc (rho : nat -> nat) (c : nat * Z * nat * nat) : nat * Z * nat * nat :=
  match c with (q, x, np, nr) => (rho q, x, np, nr) end.

Section Repos.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Lemma node_run_repos : forall rho f n s,
  (forall ns s0, run uo bo O f (repos rho ns) s0
                 = (let '(tr, o) := run uo bo O f ns s0 in (map (rl rho) tr, o))) ->
  node_run uo bo O (run uo bo O f) (repos1 rho n) s
  = (let '(t, o) := node_run uo bo O (run uo bo O f) n s in (map (rl rho) t, o)).
Proof.
  intros rho f n s IH.
  destruct n as [p i | p res body | p res body | p res he thn els | p l | p l | p ls d | p | p | p x np nr
                | p np nr wm]; cbn [repos1 node_run].
  - reflexivity.
  - change (map (repos1 rho) body) with (repos rho body). rewrite IH.
    destruct (run uo bo O f body (with_stk s [])) as [t o]. reflexivity.
  - change (map (repos1 rho) body) with (repos rho body). rewrite IH.
    destruct (run uo bo O f body (with_stk s [])) as [t o].
    destruct o as [s' | [|l] s' | s' | |]; try reflexivity.
    change [NLoop (rho p) res (repos rho body)] with (repos rho [NLoop p res body]). rewrite IH.
    destruct (run uo bo O f [NLoop p res body] (with_stk s' (cstk s))) as [t' o'].
    cbn [map]. rewrite map_app. reflexivity.
  - destruct (cstk s) as [|c st]; [reflexivity |].
    destruct (u32 c =? 0).
    + change (map (repos1 rho) els) with (repos rho els). rewrite IH.
      destruct (run uo bo O f els (with_stk s [])) as [t o]. reflexivity.
    + change (map (repos1 rho) thn) with (repos rho thn). rewrite IH.
      destruct (run uo bo O f thn (with_stk s [])) as [t o]. reflexivity.
  - reflexivity.
  - destruct (cstk s) as [|c st]; reflexivity.
  - destruct (cstk s) as [|c st]; reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
Qed.

Theorem run_repos : forall rho f ns s,
  run uo bo O f (repos rho ns) s = (let '(tr, o) := run uo bo O f ns s in (map (rl rho) tr, o)).
Proof.
  intros rho. induction f as [|f IH]; intros ns s.
  - reflexivity.
  - destruct ns as [|n r]; [reflexivity |].
    unfold repos. cbn [map run]. change (map (repos1 rho) r) with (repos rho r).
    rewrite (node_run_repos rho f n s IH).
    destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1].
    destruct o1 as [s' | l s' | s' | |]; try reflexivity.
    rewrite IH. destruct (run uo bo O f r s') as [t2 o2]. rewrite map_app. reflexivity.
Qed.

End Repos.

Section Exec.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.

(* An execution that follows its calls, of a function whose tree is `T0`
   with its start bytes replaced: a run of `T0`, every call of `T0` it comes
   to followed as the execution follows it. *)
Theorem exec_r_repos : forall rho T0 d f Or fuel s tr o,
  trees f = Some (repos rho T0) ->
  calls (repos rho T0) = map (rc rho) (calls T0) ->
  exec_r uo bo trees tbl (S d) f Or fuel s tr o ->
  exists tr0,
    run uo bo Or fuel T0 s = (tr0, o)
    /\ forall q x np nr y, In (q, x, np, nr) (calls T0) -> In (q, y) tr0 ->
         (np <= length (cstk y))%nat
         /\ ((0 <= x
              /\ exists O' fuel' s' tr' o' sf,
                   exec_r uo bo trees tbl d x O' fuel' s' tr' o'
                   /\ entered np y s' /\ outst o' sf /\ handed_back Or nr y sf)
             \/ (x < 0
                 /\ exists t O' fuel' s' tr' o' sf,
                      In t tbl /\ exec_r uo bo trees tbl d t O' fuel' s' tr' o'
                      /\ cmem s' = cmem y /\ cglo s' = cglo y /\ outst o' sf
                      /\ omem Or (cev y) = cmem sf /\ oglo Or (cev y) = cglo sf)
             \/ (0 <= x /\ trees x = None /\ oglo Or (cev y) = cglo y)).
Proof.
  intros rho T0 d f Or fuel s tr o Hf Hc He.
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & Hcalls). rewrite Hf in Ht. injection Ht as <-.
  rewrite run_repos in Hrun. destruct (run uo bo Or fuel T0 s) as [tr0 o0]. injection Hrun as <- <-.
  exists tr0. split; [reflexivity |].
  intros q x np nr y Hin Hy.
  apply (Hcalls (rho q) x np nr y).
  - rewrite Hc. change (rho q, x, np, nr) with (rc rho (q, x, np, nr)). apply in_map. exact Hin.
  - change (rho q, y) with (rl rho (q, y)). apply in_map. exact Hy.
Qed.

End Exec.

Print Assumptions run_repos.
Print Assumptions exec_r_repos.

(* ══ THE KERNEL'S CHECK ════════════════════════════════════════════════ *)

(* The replacement two lists of start bytes make, paired in order. *)
Definition relab (m : list (nat * nat)) (p : nat) : nat :=
  match List.find (fun e : nat * nat => Nat.eqb (fst e) p) m with
  | Some e => snd e
  | None => p
  end.

(* Function `g` of the module, a direct call's index, has the tree `T0` with
   its start bytes replaced by `g`'s own. *)
Definition same_upto (MT : list (Z * list node)) (T0 : list node) (g : Z) : bool :=
  (0 <=? g) && match tab MT g with
               | Some t => tree_eqb t (repos (relab (combine (poss T0) (poss t))) T0)
               | None => false
               end.

Lemma same_upto_at : forall wasm T0 g,
  same_upto (module_trees wasm) T0 g = true ->
  0 <= g /\ exists rho, tab (module_trees wasm) g = Some (repos rho T0).
Proof.
  intros wasm T0 g H. unfold same_upto in H. apply andb_true_iff in H. destruct H as [H0 H].
  apply Z.leb_le in H0. split; [exact H0 |].
  destruct (tab (module_trees wasm) g) as [t|] eqn:Et; [| discriminate H].
  apply tree_eqb_eq in H. exists (relab (combine (poss T0) (poss t))). rewrite H at 1. reflexivity.
Qed.

Lemma same_upto_is : forall wasm T0 g,
  same_upto (module_trees wasm) T0 g = true -> exists rho, module_tree wasm g = Some (repos rho T0).
Proof.
  intros wasm T0 g H. destruct (same_upto_at wasm T0 g H) as (_ & rho & Et).
  exists rho. exact (module_trees_sound wasm g _ (tab_in (module_trees wasm) g _ Et)).
Qed.

Print Assumptions same_upto_at.
