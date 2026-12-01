(* Almide trust spine — a global NO FUNCTION OF THE MODULE SETS keeps its
   value through the module's own execution.

   The routine that gives a block up, and the one that takes a reference,
   test the block against a FLOOR: a global under whose value a block is
   static data and is left alone. The heap theorems ask of each step that
   the block lies under (or not under) the floor "as the globals then are".
   What makes the floor one number for a whole run is of the module's bytes:
   no body holds a `global.set` of that global.

     never_sets MT g     the kernel's check: no tree of the module holds
                         `global.set g` (GuardCalleeExec.v's `no_gset`, of
                         every tree).
     exec_r_keeps_global an execution that follows its calls (GuardCalleeExec
                         .v's `exec_r`), every function with a tree holding no
                         `global.set g`: where it ends in a state, `g` is as
                         it was. A call of an import, a call through the
                         table, `memory.size` and `memory.grow` change no
                         global in that execution.
     module_keeps_global the same of the module's own execution `mfun`
                         (GuardPartModExec.v), over the trees the kernel reads
                         of the module: whatever function is called, from
                         whatever state, at whatever depth -- an answer that
                         is a state has `g` as it was.
     floor_fixed         the check a module's floor is asked: never set, and
                         starting as a constant between 0 and a bound.

   NOT SAID: that the floor's global IS the global a given routine tests
   (GuardPartStrictGrow.v's `floor_of` names it per routine); that an import
   leaves the globals in an ENGINE (in `mfun` a call of a function without a
   tree is answered with the globals it was come to: a definition); anything
   of the code between two calls that the chain's theorem takes as a step
   given (its premises are of the state it leaves). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut.
Import ListNotations.
Open Scope Z_scope.

Section Keeps.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable g : Z.

Hypothesis Hno : forall f t, trees f = Some t -> no_gset g t = true.

Theorem exec_r_keeps_global : forall d f Or fuel s tr o s',
  exec_r uo bo trees tbl d f Or fuel s tr o -> outst o s' -> cglo s' g = cglo s g.
Proof using Hno.
  induction d as [|d IH]; intros f Or fuel s tr o s' He Hs'; [destruct He |].
  cbn [exec_r] in He. destruct He as (tree & Et & Hrun & Hcalls).
  assert (Hk : keeps Or g (cposs tree) tr).
  { unfold keeps. intros q y Hq Hy.
    destruct (cposs_calls tree q Hq) as (x & np & nr & Hin).
    destruct (Hcalls q x np nr y Hin Hy) as [_ [H | [H | H]]].
    - destruct H as (_ & O' & fuel' & s0 & tr' & o' & sf & He' & (_ & Eg & _) & Hsf & (_ & Bg & _)).
      rewrite Bg. rewrite (IH x O' fuel' s0 tr' o' sf He' Hsf). rewrite Eg. reflexivity.
    - destruct H as (_ & t & O' & fuel' & s0 & tr' & o' & sf & _ & He' & _ & Eg & Hsf & _ & Bg).
      rewrite Bg. rewrite (IH t O' fuel' s0 tr' o' sf He' Hsf). rewrite Eg. reflexivity.
    - destruct H as (_ & _ & Bg). rewrite Bg. reflexivity. }
  exact (proj2 (run_keeps_global uo bo Or g fuel tree s tr o Hrun (Hno f tree Et) Hk) s' Hs').
Qed.

End Keeps.

Print Assumptions exec_r_keeps_global.

(* ══ OF A MODULE ════════════════════════════════════════════════════════ *)

Definition never_sets (MT : list (Z * list node)) (g : Z) : bool := forallb (fun ft => no_gset g (snd ft)) MT.

Lemma never_sets_tab : forall MT g f t, never_sets MT g = true -> tab MT f = Some t -> no_gset g t = true.
Proof.
  intros MT g f t H Ht. unfold never_sets in H. rewrite forallb_forall in H.
  exact (H (f, t) (tab_in MT f t Ht)).
Qed.

Theorem module_keeps_global : forall wasm g,
  never_sets (module_trees wasm) g = true ->
  forall uo bo tbl Env Tgt d fuel path f s tr o s',
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f s = Some (tr, o) -> end_state o = Some s' ->
    cglo s' g = cglo s g.
Proof.
  intros wasm g Hn uo bo tbl Env Tgt d fuel path f s tr o s' Em Hend.
  pose proof (end_outst o s' Hend) as Hs'.
  destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel path f s tr o s'
              Em Hs') as (Or & He).
  exact (exec_r_keeps_global uo bo (tab (module_trees wasm)) tbl g
           (fun f0 t Ht => never_sets_tab (module_trees wasm) g f0 t Hn Ht) d f Or fuel s tr o s' He Hs').
Qed.

(* The floor: never set by a body, and starting as a constant between 0 and
   `top` (the heap's base, where the theorem of the module's start names
   one). *)
Definition floor_fixed (wasm : list Z) (gd top : Z) : bool :=
  never_sets (module_trees wasm) gd
  && match module_global wasm gd with Some v => (0 <=? v) && (v <=? top) | None => false end.

Theorem floor_fixed_keeps : forall wasm gd top,
  floor_fixed wasm gd top = true ->
  (exists v, module_global wasm gd = Some v /\ 0 <= v <= top)
  /\ forall uo bo tbl Env Tgt d fuel path f s tr o s',
       mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f s = Some (tr, o) -> end_state o = Some s' ->
       cglo s' gd = cglo s gd.
Proof.
  intros wasm gd top H. unfold floor_fixed in H. apply andb_true_iff in H. destruct H as [Hn Hv].
  split.
  - destruct (module_global wasm gd) as [v |]; [| discriminate Hv].
    apply andb_true_iff in Hv. destruct Hv as [H1 H2]. apply Z.leb_le in H1. apply Z.leb_le in H2.
    exists v. split; [reflexivity | lia].
  - exact (module_keeps_global wasm gd Hn).
Qed.

(* A module of one function `(func i32.const 5 global.set 0)` and one global
   that may be set: the kernel reads that its global 0 is set by a body, and
   that a global 1 is set by none. *)
Definition ex_sets_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0;
    1; 4; 1; 96; 0; 0;
    3; 2; 1; 0;
    6; 6; 1; 127; 1; 65; 0; 11;
    10; 8; 1; 6; 0; 65; 5; 36; 0; 11 ].

Example ex_never_sets :
  never_sets (module_trees ex_sets_mod) 0 = false /\ never_sets (module_trees ex_sets_mod) 1 = true
  /\ floor_fixed ex_sets_mod 0 100 = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

Print Assumptions never_sets_tab.
Print Assumptions module_keeps_global.
Print Assumptions floor_fixed_keeps.
Print Assumptions ex_never_sets.
