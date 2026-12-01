(* Almide trust spine — a call of a function that ONLY READS is a step of the
   chain that changes nothing.

   GuardPartHeapWorld.v's chain (`calls_from`) takes the code between two
   calls of the routines as steps given, each said by what it leaves. Of one
   kind of code that is a theorem, of the module's bytes:

     reads_only         the kernel's check of a tree: GuardWasmFrame.v's `wsum`
                        says it may write no memory and set no global -- it
                        holds no store, no `memory.copy`, no `memory.fill`,
                        no `global.set` and NO CALL (a call may do any of
                        them). What is left reads memory, locals and globals,
                        computes, branches and loops.
     reads_only_ends    where the module's own execution of such a function
                        (GuardPartModExec.v's `mfun`) ends in a state, the
                        memory and every global are what it was entered with
                        (GuardWasmFrame.v's `frame`).
     calls_reads_only   so a call of it, from whatever state a chain has come
                        to, is a step: the chain goes on from the same memory,
                        the same globals and the same objects. Nothing is
                        asked of its operands.
     call_counts        a count and no statement, per module: the trees
                        `reads_only` answers `true` for, and of ALL the calls
                        the module's trees hold (GuardCalleeExec.v's `calls`:
                        a call by index, each place counted once), those whose
                        callee is such a tree.

   NOT SAID: that such a call ENDS (it may loop, or trap); anything of a
   function that calls another, however little that one does (the check is of
   one tree: a function that calls only functions that only read is not
   counted); that the memory it READS is what an engine's memory holds past
   its end (the reference run's memory is every address); calls through the
   table. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartHeapWorld.
Import ListNotations.
Open Scope Z_scope.

Definition reads_only (t : list node) : bool :=
  match wsum (S (S (wts t))) t ([], false, false) with
  | Some (_, false, false) => true
  | _ => false
  end.

Theorem reads_only_ends : forall wasm f tf,
  tab (module_trees wasm) f = Some tf -> reads_only tf = true ->
  forall uo bo tbl Env Tgt loc mem glo s' path ev,
    ends uo bo wasm tbl Env Tgt f loc mem glo s' path ev -> cmem s' = mem /\ cglo s' = glo.
Proof.
  intros wasm f tf Tf Hr uo bo tbl Env Tgt loc mem glo s' path ev (d & fuel & tr & o & Em & Hend).
  pose proof (end_outst o s' Hend) as Hs'.
  destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel path f _ tr o s'
              Em Hs') as (Or & He).
  destruct d as [|d]; [destruct He |].
  cbn [exec_r] in He. destruct He as (tree & Ht & Hrun & _). rewrite Tf in Ht. injection Ht as <-.
  unfold reads_only in Hr.
  destruct (wsum (S (S (wts tf))) tf ([], false, false)) as [[[xs m] g]|] eqn:W; [| discriminate Hr].
  destruct m; [discriminate Hr |]. destruct g; [discriminate Hr |].
  destruct (GuardWasmFrame.frame uo bo Or fuel tf _ tr o Hrun _ _ _ W s' Hs') as (_ & Fm & Fg).
  split; [exact (Fm eq_refl) | exact (Fg eq_refl)].
Qed.

Theorem calls_reads_only : forall uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 f tf path loc ev s',
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  tab (module_trees wasm) f = Some tf -> reads_only tf = true ->
  ends uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 f tf path loc ev s' Hc Tf Hr He.
  destruct (reads_only_ends wasm f tf Tf Hr uo bo tbl Env Tgt loc mem1 glo1 s' path ev He) as [-> ->].
  exact Hc.
Qed.

(* ══ A COUNT ════════════════════════════════════════════════════════════ *)

(* The functions whose tree only reads. *)
Definition reads_only_fns (MT : list (Z * list node)) : list Z :=
  map fst (filter (fun ft => reads_only (snd ft)) MT).

(* Of the calls by index the trees hold: those of such a function, and all. *)
Definition count_calls (MT : list (Z * list node)) (ro : list Z) : nat * nat :=
  fold_left (fun acc ft =>
               fold_left (fun a c => (if existsb (Z.eqb (snd (fst (fst c)))) ro then S (fst a) else fst a, S (snd a)))
                         (calls (snd ft)) acc)
            MT (O, O).

(* (the trees that only read, (the calls of one of them, the calls in all)) *)
Definition call_counts (MT : list (Z * list node)) : nat * (nat * nat) :=
  let ro := reads_only_fns MT in (length ro, count_calls MT ro).

(* A row of the first count IS the check. *)
Lemma reads_only_fns_in : forall MT f,
  In f (reads_only_fns MT) -> exists t, In (f, t) MT /\ reads_only t = true.
Proof.
  intros MT f H. unfold reads_only_fns in H. apply in_map_iff in H. destruct H as ([f0 t] & E & Hin).
  cbn [fst] in E. subst f0. apply filter_In in Hin. destruct Hin as [Hin Hr]. exists t. split; [exact Hin | exact Hr].
Qed.

(* A module of three functions and one page of memory: function 0 `(param
   i32) (result i32) local.get 0 i32.load` only reads; function 1 stores;
   function 2 calls function 0 twice and function 1 once. One tree only
   reads, and of the three calls two are calls of it. *)
Definition ex_ro_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0;
    1; 9; 2; 96; 1; 127; 1; 127; 96; 0; 0;
    3; 4; 3; 0; 1; 1;
    5; 3; 1; 0; 1;
    10; 38; 3;
      7; 0; 32; 0; 40; 2; 0; 11;
      9; 0; 65; 0; 65; 7; 54; 2; 0; 11;
      18; 1; 1; 127; 65; 0; 16; 0; 33; 0; 65; 4; 16; 0; 33; 0; 16; 1; 11 ].

Example ex_ro_counts : call_counts (module_trees ex_ro_mod) = (1%nat, (2%nat, 3%nat)).
Proof. vm_compute. reflexivity. Qed.

Print Assumptions reads_only_ends.
Print Assumptions calls_reads_only.
Print Assumptions reads_only_fns_in.
Print Assumptions ex_ro_counts.
